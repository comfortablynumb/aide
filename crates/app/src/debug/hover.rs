//! While the program is paused, resting the mouse on a name in the
//! editor shows its value.

use crate::ide::Ide;
use crate::lsp::HoverInfo;
use crate::target::Target;
use aide_dap::Variable;
use aide_ui::Point;

/// How long the mouse must rest on a name before its value is asked for.
const REST_MS: u64 = 400;

/// The name under the mouse whose value is wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HoverProbe {
    pub expression: String,
    /// Offset of the name's first char: the value is shown there.
    pub offset: usize,
    /// When to ask, in clock milliseconds.
    pub due: u64,
    pub asked: bool,
    /// The value is on screen.
    pub shown: bool,
}

/// Whether `text` is a name a debugger can evaluate.
fn is_name(text: &str) -> bool {
    let mut letters = text.chars();
    letters.next().is_some_and(|first| first.is_alphabetic() || first == '_') && letters.all(|letter| letter.is_alphanumeric() || letter == '_')
}

impl Ide {
    /// The name of the active editor at a window position.
    fn name_at(&self, position: Point) -> Option<(String, usize)> {
        let over_text = self.scene.hit_test(position).is_some_and(|hit| hit.target == Target::EditorText);
        let offset = self.editor_offset_at(position).filter(|_| over_text)?;
        let rope = self.editors.active_document()?.rope();
        let range = aide_text::movement::word_range_at(rope, offset);
        let text = rope.slice(range.clone()).to_string();
        is_name(&text).then_some((text, range.start))
    }

    /// The mouse moved: notes the name under it, if the program is paused.
    pub(crate) fn debug_hover_at(&mut self, position: Point) {
        let found = if self.debug.stop.is_some() { self.name_at(position) } else { None };
        let same = self.debug.hover.as_ref().map(|probe| probe.offset) == found.as_ref().map(|(_, offset)| *offset);

        if same {
            return;
        }

        if self.debug.hover.take().is_some_and(|probe| probe.shown) {
            self.lsp.hover = None;
            self.request_redraw();
        }

        let due = self.services.clock.now_ms() + REST_MS;
        self.debug.hover = found.map(|(expression, offset)| HoverProbe { expression, offset, due, asked: false, shown: false });
    }

    /// Milliseconds until the value under the mouse is asked for.
    pub(crate) fn debug_hover_wait(&self) -> Option<u64> {
        let probe = self.debug.hover.as_ref().filter(|probe| !probe.asked)?;
        Some(probe.due.saturating_sub(self.services.clock.now_ms()))
    }

    /// Asks for the value once the mouse has rested long enough.
    pub(crate) fn debug_hover_tick(&mut self) {
        if self.debug_hover_wait() != Some(0) {
            return;
        }

        let frame = self.debug.current_frame().map(|frame| frame.id);
        let Some(probe) = &mut self.debug.hover else {
            return;
        };
        probe.asked = true;
        let expression = probe.expression.clone();
        self.with_session(|session| session.evaluate(&expression, frame, "hover"));
    }

    /// An evaluation arrived: shows it if it is the one the mouse waits for.
    pub(crate) fn debug_hover_result(&mut self, expression: &str, result: &Result<Variable, String>) {
        let Some(probe) = self.debug.hover.as_mut().filter(|probe| probe.asked && !probe.shown && probe.expression == expression) else {
            return;
        };
        let Ok(variable) = result else {
            return;
        };
        probe.shown = true;
        let kind = if variable.type_name.is_empty() { String::new() } else { format!("\n{}", variable.type_name) };
        self.lsp.hover = Some(HoverInfo { text: format!("{expression} = {}{kind}", variable.value), offset: probe.offset });
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::test_support::{paused, respond};
    use serde_json::json;

    #[test]
    fn only_names_are_asked_for() {
        assert!(is_name("total") && is_name("_x1"));
        assert!(!is_name("") && !is_name("12") && !is_name("a+b") && !is_name("  "));
    }

    #[test]
    fn a_value_arrives_for_the_name_that_was_asked_and_goes_when_the_mouse_leaves() {
        let mut ide = paused();
        ide.debug.hover = Some(HoverProbe { expression: "total".into(), offset: 21, due: 0, asked: false, shown: false });
        assert_eq!(ide.debug_hover_wait(), Some(0));
        ide.debug_hover_tick();
        assert_eq!(ide.debug_hover_wait(), None, "asked once");
        ide.debug_hover_result("other", &Err("no".into()));
        assert!(ide.lsp.hover.is_none());
        respond(&mut ide, 9, json!({ "result": "4", "type": "int" }));
        assert_eq!(ide.lsp.hover.as_ref().map(|hover| (hover.text.as_str(), hover.offset)), Some(("total = 4\nint", 21)));
        ide.debug_hover_at(Point::new(-5.0, -5.0));
        assert!(ide.lsp.hover.is_none() && ide.debug.hover.is_none());
    }

    #[test]
    fn resting_the_mouse_on_a_name_notes_it() {
        let mut ide = paused();
        ide.paint_whole();
        let text = ide.geometry.editor_text;
        let (line, cell) = (ide.metrics.line, ide.metrics.cell);
        let rope = ide.editors.active_document().unwrap().rope().to_string();
        let column = rope.lines().nth(1).unwrap().find("total").expect("the sample's second line names total");
        ide.debug_hover_at(Point::new(text.x + (column as f32 + 1.5) * cell, text.y + 1.5 * line));
        assert_eq!(ide.debug.hover.as_ref().map(|probe| probe.expression.as_str()), Some("total"));
    }
}
