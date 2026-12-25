//! Line endings and indentation of the active file: shown in the status
//! bar, changed from its menus. The indentation is found from the text
//! unless the project says how its files are indented.

use crate::ide::Ide;
use crate::menu::{MenuAction, MenuItem};
use aide_editor::{convert_indent, Document};
use aide_text::LineEnding;
use aide_workspace::{detect_indent, Indent, IndentStyle};

/// The indentations offered in the menu.
const OFFERED: [Indent; 5] = [
    Indent { style: IndentStyle::Spaces, width: 2 },
    Indent { style: IndentStyle::Spaces, width: 4 },
    Indent { style: IndentStyle::Spaces, width: 8 },
    Indent { style: IndentStyle::Tabs, width: 4 },
    Indent { style: IndentStyle::Tabs, width: 8 },
];

fn offered_label(indent: Indent) -> String {
    match indent.style {
        IndentStyle::Tabs => format!("Tabs, shown {} wide", indent.width),
        IndentStyle::Spaces => indent.label(),
    }
}

impl Ide {
    /// Indents a file just read the way its text is.
    pub(crate) fn detect_indentation(&self, document: &mut Document, text: &str) {
        let path = document.path.clone().unwrap_or_default();

        if document.settings.detect_indentation && !self.settings.project_sets_indent(&path, document.language.as_deref().unwrap_or_default()) {
            document.set_indent(detect_indent(text, document.settings.indent_width));
        }
    }

    fn text_tab(&self) -> Result<usize, String> {
        let index = self.editors.active.ok_or("no file is open")?;
        let is_text = self.editors.document(index).is_some_and(|document| !document.is_picture());
        is_text.then_some(index).ok_or_else(|| "an image has no lines".to_string())
    }

    /// Ends the lines of the active file in another way from the next
    /// saving on.
    pub fn set_line_ending(&mut self, ending: LineEnding) -> Result<(), String> {
        let index = self.text_tab()?;
        let (document, _) = self.editors.pair_mut(index).ok_or("no file is open")?;

        if document.set_line_ending(ending) {
            self.set_status(format!("Saving writes the file with {} line endings", ending.name()));
            self.request_redraw();
        }

        Ok(())
    }

    /// What Tab puts into the active file from now on; its text stays.
    pub fn set_indentation(&mut self, indent: Indent) -> Result<(), String> {
        let index = self.text_tab()?;
        let (document, _) = self.editors.pair_mut(index).ok_or("no file is open")?;
        document.set_indent(Some(indent));
        self.set_status(format!("Indentation: {}", offered_label(indent)));
        self.request_redraw();
        Ok(())
    }

    /// Writes the indentation of the whole file in `style`, as one step to
    /// undo. Returns how many lines changed.
    pub fn convert_indentation(&mut self, style: IndentStyle) -> Result<usize, String> {
        let index = self.text_tab()?;
        let document = self.editors.document(index).ok_or("no file is open")?;
        let width = document.settings.indent_width;
        let edits = convert_indent(document.rope(), style, width);
        let count = edits.len();

        if count > 0 {
            self.apply_edits_to_tab(index, edits).map_err(|error| error.to_string())?;
        }

        self.set_indentation(Indent { style, width })?;
        let what = if style == IndentStyle::Tabs { "tabs" } else { "spaces" };
        self.set_status(format!("Indented {} with {what}", crate::util::count_of(count, "line", "s")));
        Ok(count)
    }

    pub(crate) fn open_line_ending_menu(&mut self) {
        let Some(current) = self.editors.active_document().map(|document| document.buffer().line_ending()) else {
            return;
        };
        let item = |ending: LineEnding| MenuItem {
            label: format!("{} ({})", ending.name(), if ending == LineEnding::Lf { "Linux, macOS" } else { "Windows" }),
            action: MenuAction::LineEnding(ending),
            separated: false,
            checked: ending == current,
        };
        self.open_status_menu(LineEnding::ALL.map(item).into(), 440.0);
    }

    pub(crate) fn open_indentation_menu(&mut self) {
        let Some(current) = self.editors.active_document().map(|document| document.settings.indent()) else {
            return;
        };
        let item = |indent: Indent| MenuItem {
            label: offered_label(indent),
            action: MenuAction::Indentation(indent),
            separated: indent == OFFERED[3],
            checked: indent == current,
        };
        let convert = |label: &str, command: &'static str, separated: bool| MenuItem {
            label: label.to_string(),
            action: MenuAction::Command(command),
            separated,
            checked: false,
        };
        let mut items: Vec<MenuItem> = OFFERED.into_iter().map(item).collect();
        items.push(convert("Convert File to Spaces", "editor.indentation_to_spaces", true));
        items.push(convert("Convert File to Tabs", "editor.indentation_to_tabs", false));
        self.open_status_menu(items, 520.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn ide(fs: MemoryFs) -> Ide {
        let mut ide = Ide::new(test_services(fs.with_file("/w/a.js", "f() {\r\n  a;\r\n  b;\r\n}\r\n").with_file("/w/b.js", "f() {\n\ta;\n}\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.js").unwrap();
        ide
    }

    fn indent(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().settings.indent().label()
    }

    #[test]
    fn a_file_is_indented_the_way_it_was() {
        let mut ide = ide(MemoryFs::new());
        assert_eq!(indent(&ide), "2 spaces");
        ide.apply_settings();
        assert_eq!(indent(&ide), "2 spaces", "changing a setting does not lose it");
        ide.edit(EditorAction::Tab);
        assert!(ide.editors.active_document().unwrap().buffer().text().starts_with("  f()"));
        ide.open_file("/w/b.js").unwrap();
        assert_eq!(indent(&ide), "Tabs");
    }

    #[test]
    fn what_the_project_says_goes_before_the_text() {
        let set = ide(MemoryFs::new().with_file("/w/.editorconfig", "[*.js]\nindent_size = 8\n"));
        assert_eq!(indent(&set), "8 spaces");
        let off = ide(MemoryFs::new().with_file("/w/.aide/settings.toml", "[editor]\ndetect_indentation = false\n"));
        assert_eq!(indent(&off), "4 spaces");
    }

    #[test]
    fn line_endings_change_when_saving() {
        let mut ide = ide(MemoryFs::new());
        ide.set_line_ending(LineEnding::CrLf).unwrap();
        assert!(!ide.editors.active_document().unwrap().buffer().is_dirty(), "it has them already");
        ide.open_line_ending_menu();
        assert_eq!(ide.menu.as_ref().unwrap().items.iter().map(|item| item.checked).collect::<Vec<_>>(), [false, true]);
        ide.set_line_ending(LineEnding::Lf).unwrap();
        ide.save_tab(0).unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/a.js").unwrap(), "f() {\n  a;\n  b;\n}\n");
    }

    #[test]
    fn a_file_is_converted_in_one_step() {
        let mut ide = ide(MemoryFs::new());
        let text = |ide: &Ide| ide.editors.active_document().unwrap().buffer().text();
        assert_eq!(ide.convert_indentation(IndentStyle::Tabs).unwrap(), 2);
        assert_eq!((text(&ide).as_str(), indent(&ide).as_str()), ("f() {\n\ta;\n\tb;\n}\n", "Tabs"));
        ide.edit(EditorAction::Undo);
        assert_eq!(text(&ide), "f() {\n  a;\n  b;\n}\n");
        ide.open_indentation_menu();
        assert_eq!(ide.menu.as_ref().unwrap().items.len(), 7);
    }
}
