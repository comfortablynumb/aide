//! The Debug tool window as text: its status line, and its content for
//! agents and tests.

use super::ui::TreeLine;
use super::VarRow;
use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use aide_dap::Frame;
use aide_workspace::file_name_of;

/// Where a frame is: `main.rs:12`, or nothing without source.
pub fn frame_place(frame: &Frame) -> String {
    frame.path.as_deref().map(|path| format!("{}:{}", file_name_of(path), frame.line)).unwrap_or_default()
}

/// A frame's function without the return type and the parameters some
/// debuggers put around it: `void demo::main(int)` is `demo::main`.
pub fn short_frame_name(name: &str) -> &str {
    let mut depth = 0usize;
    let mut start = 0;

    for (at, letter) in name.char_indices() {
        match letter {
            '(' if depth == 0 && at > start => return &name[start..at],
            '<' | '(' => depth += 1,
            '>' | ')' => depth = depth.saturating_sub(1),
            ' ' if depth == 0 => start = at + 1,
            _ => {}
        }
    }

    name
}

/// The parts of a tree line: arrow, name, type and value.
pub struct RowText {
    pub arrow: &'static str,
    pub name: String,
    pub kind: String,
    pub value: String,
}

pub fn row_text(row: &VarRow) -> RowText {
    let arrow = match (row.variable.reference > 0, row.expanded) {
        (false, _) => "",
        (true, false) => "\u{25B8}",
        (true, true) => "\u{25BE}",
    };
    let kind = if row.variable.type_name.is_empty() { String::new() } else { format!("{{{}}}", row.variable.type_name) };
    RowText { arrow, name: row.variable.name.clone(), kind, value: row.variable.value.clone() }
}

impl Ide {
    /// One line describing what the debugger is doing.
    pub fn debug_status(&self) -> String {
        let debug = &self.debug;
        let name = debug.name().unwrap_or("the program");

        match (debug.phase(), &debug.stop) {
            ("stopped", Some(stop)) => {
                let place = debug.current_frame().map(|frame| format!(" in {}", short_frame_name(&frame.name))).unwrap_or_default();
                format!("Paused{place}: {}", if stop.description.is_empty() { &stop.reason } else { &stop.description })
            }
            ("building", _) => "Building before debugging\u{2026}".to_string(),
            ("starting", _) => format!("Starting {name}\u{2026}"),
            ("running", _) => format!("{name} is running"),
            _ => "Not debugging".to_string(),
        }
    }

    fn tree_text(&self, line: TreeLine) -> String {
        let row = self.debug_row(line);
        let text = row_text(row);
        let error = self.watch_error(line);
        let value = match error {
            Some(error) => format!(" = {error}"),
            None if text.value.is_empty() => String::new(),
            None => format!(" = {}", text.value),
        };
        format!("{}{} {}{value}", "  ".repeat(line.depth), if text.arrow.is_empty() { " " } else { text.arrow }, text.name)
    }

    /// The window as lines of text: status, frames, then the tree.
    pub fn debug_lines(&self) -> Vec<PanelLine> {
        let debug = &self.debug;
        let plain = |text: String, tone: Tone| PanelLine { text, tone, location: None };
        let mut lines = vec![plain(self.debug_status(), if debug.stop.is_some() { Tone::Warning } else { Tone::Dim })];
        let frame = |(index, frame): (usize, &Frame)| {
            let marker = if index == debug.frame { "\u{2192}" } else { " " };
            plain(format!("{marker} {}  {}", short_frame_name(&frame.name), frame_place(frame)).trim_end().to_string(), Tone::Normal)
        };
        lines.extend(debug.frames.iter().enumerate().map(frame));
        lines.extend(self.debug_tree().into_iter().map(|line| plain(self.tree_text(line), Tone::Normal)));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_names_lose_return_type_and_parameters() {
        assert_eq!(short_frame_name("static unsigned __int64 rust_demo::sum_of_squares(unsigned __int64)"), "rust_demo::sum_of_squares");
        assert_eq!(short_frame_name("void core::ops::FnOnce::call_once<void (*)(),tuple$<> >( *)"), "core::ops::FnOnce::call_once<void (*)(),tuple$<> >");
        assert_eq!(
            (short_frame_name("main.Initials"), short_frame_name("main"), short_frame_name("0x00007FF7E8F71037")),
            ("main.Initials", "main", "0x00007FF7E8F71037")
        );
        assert_eq!(short_frame_name("(anonymous namespace)::run(int)"), "(anonymous namespace)::run");
    }
}
