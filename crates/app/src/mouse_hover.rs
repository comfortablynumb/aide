//! Resting the mouse on a name shows its documentation, and on marked
//! text what is wrong with it. While a program is paused the debugger
//! shows values instead.

use crate::ide::Ide;
use crate::lsp::HoverInfo;
use aide_lsp::{LspPosition, Pending, Request};
use aide_text::Rope;

/// How long the mouse must rest before something is shown.
const REST_MS: u64 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Nothing happens before this moment, in clock milliseconds.
    Due(u64),
    /// The server was asked, with this request.
    Asked(u64),
    /// There is nothing left to do until the mouse is somewhere else.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Probe {
    /// Offset the tooltip belongs to: where the name or the mark begins.
    offset: usize,
    is_name: bool,
    problems: String,
    stage: Stage,
    shown: bool,
}

/// What the mouse rests on in the active editor.
#[derive(Debug, Default)]
pub(crate) struct MouseHover(Option<Probe>);

/// The messages of the marks at `offset`, and where the first begins.
fn problems_at(marks: &[aide_lsp::Diagnostic], rope: &Rope, offset: usize) -> Option<(usize, String)> {
    let line = rope.char_to_line(offset);
    let here = marks.iter().filter(|mark| (mark.range.start.line..=mark.range.end.line).contains(&line));
    let found: Vec<(usize, &str)> = here
        .filter_map(|mark| {
            let (start, end) = (mark.range.start.to_offset(rope), mark.range.end.to_offset(rope));
            (start..end.max(start + 1)).contains(&offset).then_some((start, mark.message.as_str()))
        })
        .collect();
    let text = found.iter().map(|(_, message)| *message).collect::<Vec<_>>().join("\n");
    found.first().map(|(start, _)| (*start, text))
}

impl Ide {
    /// What is under the mouse that has something to say.
    fn hover_probe(&self) -> Option<Probe> {
        let name = self.name_under_mouse();
        let position = self.input.pointer.filter(|position| self.target_at(*position) == Some(crate::target::Target::EditorText))?;
        let document = self.editors.active_document()?;
        let marks = document.path.as_ref().and_then(|path| self.lsp.raw_diagnostics.get(path)).map_or(&[][..], Vec::as_slice);
        let offset = self.editor_offset_at(position)?.min(document.rope().len_chars());
        let problems = problems_at(marks, document.rope(), offset);
        let start = name.as_ref().map(|name| name.start).or(problems.as_ref().map(|(start, _)| *start))?;
        let stage = Stage::Due(self.services.clock.now_ms() + REST_MS);
        Some(Probe { offset: start, is_name: name.is_some(), problems: problems.map(|(_, text)| text).unwrap_or_default(), stage, shown: false })
    }

    /// The mouse moved. What is shown goes when it leaves the name.
    pub(crate) fn hover_at(&mut self) {
        let found = if self.debug.stop.is_some() { None } else { self.hover_probe() };
        let place = |probe: &Option<Probe>| probe.as_ref().map(|probe| (probe.offset, probe.problems.clone()));

        if place(&found) == place(&self.input.hover.0) {
            return;
        }

        if self.input.hover.0.take().is_some_and(|probe| probe.shown) {
            self.lsp.hover = None;
            self.request_redraw();
        }

        self.input.hover.0 = found;
    }

    /// A key, a click or the wheel: nothing shows until the mouse has
    /// been somewhere else.
    pub(crate) fn quiet_hover(&mut self) {
        if let Some(probe) = &mut self.input.hover.0 {
            probe.stage = Stage::Done;
            probe.shown = false;
        }
    }

    pub(crate) fn hover_wait(&self) -> Option<u64> {
        match self.input.hover.0.as_ref()?.stage {
            Stage::Due(at) => Some(at.saturating_sub(self.services.clock.now_ms())),
            _ => None,
        }
    }

    /// Shows what is wrong, and asks for the documentation of a name,
    /// once the mouse has rested.
    pub(crate) fn hover_tick(&mut self) {
        if self.hover_wait() != Some(0) {
            return;
        }

        let busy = self.lsp.completion.is_some() || self.lsp.hover.is_some() || self.popup.is_some() || self.menu.is_some();
        let Some(probe) = self.input.hover.0.clone().filter(|_| !busy) else {
            return self.quiet_hover();
        };
        let asked = if probe.is_name { self.ask_documentation(probe.offset) } else { None };
        self.show_probe(asked.map_or(Stage::Done, Stage::Asked), None);
    }

    fn ask_documentation(&mut self, offset: usize) -> Option<u64> {
        let index = self.editors.active?;
        let document = self.editors.active_document()?;
        let (path, position) = (document.path.clone()?, LspPosition::from_offset(document.rope(), offset));
        self.lsp_request(index, Request::Hover, aide_lsp::text_document_position(&path, position), false).map(|(_, id)| id)
    }

    /// Shows the problems, and the documentation when it is there.
    fn show_probe(&mut self, stage: Stage, documentation: Option<String>) {
        let Some(probe) = &mut self.input.hover.0 else {
            return;
        };
        probe.stage = stage;
        let parts: Vec<String> = [probe.problems.clone(), documentation.unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect();

        if !parts.is_empty() {
            probe.shown = true;
            self.lsp.hover = Some(HoverInfo { text: parts.join("\n\n"), offset: probe.offset });
            self.request_redraw();
        }
    }

    /// Documentation arrived, or none could be given; false when it was
    /// asked for in another way.
    pub(crate) fn hover_answered(&mut self, pending: &Pending, text: Option<String>) -> bool {
        let awaited = pending.request == Request::Hover && self.input.hover.0.as_ref().is_some_and(|probe| probe.stage == Stage::Asked(pending.id));

        if awaited {
            self.show_probe(Stage::Done, text);
        }

        awaited
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, ManualClock};
    use aide_lsp::{Diagnostic, DiagnosticSeverity, LspRange};
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers, Point};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide() -> (Ide, Arc<ManualClock>) {
        let clock = Arc::new(ManualClock::default());
        let mut services = test_services(MemoryFs::new().with_file("/w/a.c", "int total = mean(1);\nint x;\n"));
        services.clock = clock.clone();
        let mut ide = Ide::new(services);
        ide.open_file("/w/a.c").unwrap();
        let at = |character| LspPosition { line: 0, character };
        let message = "undeclared function 'mean'".to_string();
        let mark = Diagnostic { range: LspRange { start: at(12), end: at(16) }, severity: DiagnosticSeverity::Error, message, source: String::new() };
        ide.lsp.raw_diagnostics.insert("/w/a.c".into(), vec![mark]);
        ide.paint();
        (ide, clock)
    }

    fn over(ide: &mut Ide, column: f32, line: f32) {
        let (text, metrics) = (ide.geometry.editor_text, ide.metrics);
        ide.handle_input(InputEvent::MouseMove { position: Point::new(text.x + (column + 0.4) * metrics.cell, text.y + (line + 0.5) * metrics.line) });
    }

    fn shown(ide: &Ide) -> Option<(&str, usize)> {
        ide.lsp.hover.as_ref().map(|hover| (hover.text.as_str(), hover.offset))
    }

    #[test]
    fn a_problem_shows_when_the_mouse_rests_on_it_and_goes_when_it_leaves() {
        let (mut ide, clock) = ide();
        over(&mut ide, 13.0, 0.0);
        ide.hover_tick();
        assert_eq!((shown(&ide), ide.hover_wait()), (None, Some(REST_MS)));
        clock.advance_ms(REST_MS);
        ide.hover_tick();
        assert_eq!(shown(&ide), Some(("undeclared function 'mean'", 12)));
        over(&mut ide, 14.0, 0.0);
        assert!(shown(&ide).is_some(), "still on the same name");
        over(&mut ide, 5.0, 0.0);
        assert_eq!(shown(&ide), None);
    }

    #[test]
    fn documentation_follows_the_problem_only_where_the_mouse_still_is() {
        let (mut ide, _) = ide();
        over(&mut ide, 13.0, 0.0);
        ide.input.hover.0.as_mut().unwrap().stage = Stage::Asked(7);
        let pending = |id| Pending { id, request: Request::Hover, path: "/w/a.c".into(), version: 0 };
        assert!(!ide.hover_answered(&pending(3), Some("asked with the keyboard".into())));
        assert!(ide.hover_answered(&pending(7), Some("int mean(int)".into())));
        assert_eq!(shown(&ide), Some(("undeclared function 'mean'\n\nint mean(int)", 12)));
        over(&mut ide, 4.0, 1.0);
        assert!(!ide.hover_answered(&pending(7), Some("late".into())) && shown(&ide).is_none());
    }

    #[test]
    fn typing_keeps_it_away_until_the_mouse_goes_elsewhere() {
        let (mut ide, clock) = ide();
        over(&mut ide, 13.0, 0.0);
        ide.handle_input(InputEvent::Key(KeyPress { key: Key::Escape, modifiers: Modifiers::NONE, text: None }));
        clock.advance_ms(REST_MS);
        ide.hover_tick();
        over(&mut ide, 14.0, 0.0);
        assert_eq!((shown(&ide), ide.hover_wait()), (None, None));
        over(&mut ide, 5.0, 0.0);
        over(&mut ide, 13.0, 0.0);
        assert!(ide.hover_wait().is_some());
    }
}
