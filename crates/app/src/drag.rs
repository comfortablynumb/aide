//! Dragging with the mouse: selected text to another place of the file,
//! and files of the Project tree into another folder.

use crate::file_moves::is_c_family;
use crate::form::{Form, FormButton, FormEvent, FormKind};
use crate::ide::{Focus, Ide};
use crate::target::Target;
use aide_editor::EditorAction;
use aide_text::{Edit, Selection, SelectionSet};
use aide_ui::{MouseButton, Point};
use aide_workspace::{file_name_of, parent_of, relative_to};
use std::ops::Range;

/// How far the mouse has to go before a press is no click any more.
const THRESHOLD: f32 = 5.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Load {
    /// The path of a row of the tree.
    File(String),
    /// Chars of the active file.
    Text(Range<usize>),
}

/// Where it would go now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Drop {
    Folder(String),
    Offset(usize),
}

/// What the held mouse button took hold of.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Carry {
    pub load: Load,
    from: Point,
    clicks: u8,
    /// The mouse went away from where it was pressed.
    pub moved: bool,
    pub drop: Option<Drop>,
}

impl Carry {
    pub fn new(load: Load, from: Point, clicks: u8) -> Self {
        Self { load, from, clicks, moved: false, drop: None }
    }
}

impl Ide {
    /// A press on a row of the tree. What it does waits for the release:
    /// the row may be dragged somewhere.
    pub(crate) fn press_tree_row(&mut self, path: String, (position, clicks): (Point, u8)) {
        self.focus = Focus::Tree;
        self.tree.selected = Some(path.clone());
        self.input.carry = Some(Carry::new(Load::File(path), position, clicks));
    }

    /// Takes hold of the selected text when the press was on it.
    pub(crate) fn press_selection(&mut self, position: Point) -> bool {
        let selected = self.editors.active_view().map(|view| &view.selections).filter(|selections| selections.items().len() == 1);
        let Some(range) = selected.map(|selections| selections.primary().start()..selections.primary().end()) else {
            return false;
        };

        if !self.editor_offset_at(position).is_some_and(|offset| range.contains(&offset)) {
            return false;
        }

        self.focus = Focus::Editor;
        self.input.carry = Some(Carry::new(Load::Text(range), position, 1));
        true
    }

    /// The mouse moved with the button held; false when it holds nothing.
    pub(crate) fn drag_carry(&mut self, position: Point) -> bool {
        let Some(mut carry) = self.input.carry.take() else {
            return false;
        };
        let (dx, dy) = (position.x - carry.from.x, position.y - carry.from.y);
        carry.moved |= dx.hypot(dy) > THRESHOLD;
        carry.drop = if carry.moved { self.drop_at(&carry.load, position) } else { None };
        self.input.carry = Some(carry);
        true
    }

    fn drop_at(&self, load: &Load, position: Point) -> Option<Drop> {
        match load {
            Load::Text(range) => {
                let over = self.target_at(position) == Some(Target::EditorText);
                self.editor_offset_at(position).filter(|offset| over && !range.contains(offset) && *offset != range.end).map(Drop::Offset)
            }
            Load::File(path) => {
                let root = self.workspace.as_ref().map(|workspace| workspace.root.clone())?;
                let folder = match self.target_at(position)? {
                    Target::TreeRow(over) if self.is_folder(&over) => over,
                    Target::TreeRow(over) => parent_of(&over)?.to_string(),
                    Target::TreeArea => root.clone(),
                    _ => return None,
                };
                let inside = folder == *path || folder.starts_with(&format!("{path}/"));
                (!inside && *path != root && parent_of(path) != Some(&folder)).then_some(Drop::Folder(folder))
            }
        }
    }

    /// The button went up: a click, or a drop.
    pub(crate) fn release_carry(&mut self, button: MouseButton) {
        let Some(carry) = self.input.carry.take().filter(|_| button == MouseButton::Left) else {
            return;
        };

        match (carry.load, carry.drop) {
            (Load::File(path), _) if !carry.moved => self.click_tree(&path, carry.clicks),
            (Load::Text(_), _) if !carry.moved => {
                if let Some(offset) = self.editor_offset_at(carry.from) {
                    self.edit(EditorAction::SetCursor { offset, extend: false });
                }
            }
            (Load::File(path), Some(Drop::Folder(folder))) => self.ask_to_move(path, folder),
            (Load::Text(range), Some(Drop::Offset(offset))) => self.drop_text(range, offset),
            _ => {}
        }
    }

    /// Escape lets go of what is dragged.
    pub(crate) fn cancel_carry(&mut self) -> bool {
        self.input.carry.take().is_some_and(|carry| carry.moved)
    }

    /// Moves the text, or copies it while Ctrl is held, and selects it.
    fn drop_text(&mut self, range: Range<usize>, offset: usize) {
        let (Some(index), copies) = (self.editors.active, self.input.link.is_held()) else {
            return;
        };
        let Some(text) = self.editors.document(index).map(|document| document.rope().slice(range.clone()).to_string()) else {
            return;
        };
        let insert = Edit::insert(offset, &text);
        let mut edits = if copies { vec![insert] } else { vec![Edit::delete(range.start, range.end), insert] };
        edits.sort_by_key(|edit| edit.start);
        let start = if !copies && offset > range.start { offset - range.len() } else { offset };

        if let Err(error) = self.apply_edits_to_tab(index, edits) {
            return self.set_status(error.to_string());
        }

        if let Some((_, view)) = self.editors.pair_mut(index) {
            view.selections = SelectionSet::single(Selection::new(start, start + range.len()));
        }
    }

    fn ask_to_move(&mut self, path: String, folder: String) {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).unwrap_or_default();
        let place = if folder == root { file_name_of(&root) } else { relative_to(&folder, &root) };
        let mut form = Form::new(FormKind::MovePath, "Move?");
        let includes = if self.is_folder(&path) || is_c_family(&path) { " The #include lines that name it are corrected." } else { "" };
        form.note = format!("Moves {} to {place}.{includes}", file_name_of(&path));
        form.buttons = vec![FormButton { key: "cancel", label: "Cancel", primary: false }, FormButton { key: "move", label: "Move", primary: true }];
        self.tree.moving = Some((path, folder));
        self.show_form(form);
    }

    pub(crate) fn move_form_event(&mut self, event: FormEvent) {
        let FormEvent::Button(button) = event else {
            return;
        };
        self.modals.form = None;

        if let Some((path, folder)) = self.tree.moving.take().filter(|_| button == "move") {
            let done = self.move_to_folder(&path, &folder).map(|to| self.set_status(format!("Moved to {to}")));
            self.status_of(done);
        }
    }

    /// Moves a file or folder of the project into another folder of it.
    pub fn move_to_folder(&mut self, path: &str, folder: &str) -> Result<String, String> {
        // The project folder itself is a place to move to, too.
        let (path, folder) = (self.workspace_path(path)?, self.services.fs.absolute(folder));

        if !self.is_folder(&folder) || format!("{folder}/").starts_with(&format!("{path}/")) {
            return Err(format!("{} cannot be moved to {folder}", file_name_of(&path)));
        }

        let to = self.new_path(&folder, file_name_of(&path))?;
        self.move_path(&path, &to)?;
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.txt", "one two three\n").with_file("/w/src/b.c", "#include \"c.h\"\n").with_file("/w/src/c.h", "");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.tree.toggle("/w/src");
        ide.paint();
        ide
    }

    fn press(ide: &mut Ide, position: Point) {
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
    }

    fn drag(ide: &mut Ide, from: Point, to: Point) {
        press(ide, from);
        ide.handle_input(InputEvent::MouseMove { position: to });
        ide.paint();
        ide.handle_input(InputEvent::MouseUp { position: to, button: MouseButton::Left });
    }

    fn row(ide: &Ide, path: &str) -> Point {
        let rect = ide.scene.hits.iter().find(|hit| hit.target == Target::TreeRow(path.to_string())).unwrap().rect;
        Point::new(rect.x + 60.0, rect.y + rect.h / 2.0)
    }

    fn at(ide: &Ide, column: f32) -> Point {
        let text = ide.geometry.editor_text;
        Point::new(text.x + column * ide.metrics.cell, text.y + 0.5 * ide.metrics.line)
    }

    fn with_text_selected(range: Range<usize>) -> Ide {
        let mut ide = ide();
        ide.open_file("/w/a.txt").unwrap();
        ide.edit(EditorAction::SetCursor { offset: range.start, extend: false });
        ide.edit(EditorAction::SetCursor { offset: range.end, extend: true });
        ide.paint();
        ide
    }

    fn text(ide: &Ide) -> (String, Range<usize>) {
        let selection = ide.editors.active_view().unwrap().selections.primary();
        (ide.rope_of("/w/a.txt").unwrap().to_string(), selection.start()..selection.end())
    }

    #[test]
    fn selected_text_is_moved_or_copied_with_ctrl() {
        let mut ide = with_text_selected(0..4);
        let (from, to) = (at(&ide, 1.0), at(&ide, 8.0));
        drag(&mut ide, from, to);
        assert_eq!(text(&ide), ("two one three\n".to_string(), 4..8));
        let (from, to) = (at(&ide, 5.0), at(&ide, 0.0));
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        drag(&mut ide, from, to);
        assert_eq!(text(&ide), ("one two one three\n".to_string(), 0..4));
        ide.edit(EditorAction::Undo);
        assert_eq!(text(&ide).0, "two one three\n", "one step to undo");
    }

    #[test]
    fn a_click_on_the_selection_only_puts_the_caret_there() {
        let mut ide = with_text_selected(0..7);
        let (from, off) = (at(&ide, 2.0), at(&ide, 4.0));
        drag(&mut ide, from, from);
        assert_eq!(text(&ide), ("one two three\n".to_string(), 2..2));
        let mut ide = with_text_selected(0..7);
        drag(&mut ide, from, off);
        assert_eq!(text(&ide), ("one two three\n".to_string(), 0..7), "dropped on itself");
        press(&mut ide, from);
        ide.handle_input(InputEvent::MouseMove { position: at(&ide, 9.0) });
        ide.handle_input(InputEvent::Key(KeyPress { key: Key::Escape, modifiers: Modifiers::NONE, text: None }));
        ide.handle_input(InputEvent::MouseUp { position: at(&ide, 9.0), button: MouseButton::Left });
        assert_eq!(text(&ide).0, "one two three\n", "Escape lets go");
    }

    #[test]
    fn a_file_is_moved_to_the_folder_it_is_dropped_on_after_a_question() {
        let mut ide = ide();
        let (from, to) = (row(&ide, "/w/src/c.h"), row(&ide, "/w"));
        drag(&mut ide, from, to);
        assert!(ide.services.fs.is_file("/w/src/c.h") && ide.modals.form.is_some());
        ide.move_form_event(FormEvent::Button("move"));
        ide.file_moves_tick();
        assert!(ide.services.fs.is_file("/w/c.h") && !ide.services.fs.exists("/w/src/c.h"));
        assert_eq!(ide.services.fs.read_to_string("/w/src/b.c").unwrap(), "#include \"../c.h\"\n");
        assert!(ide.move_to_folder("/w/src", "/w/src").is_err() && ide.move_to_folder("/w/c.h", "/w/a.txt").is_err());
    }

    #[test]
    fn a_file_dropped_in_its_own_folder_stays_and_a_click_opens_it() {
        let mut ide = ide();
        let (from, beside) = (row(&ide, "/w/src/c.h"), row(&ide, "/w/src/b.c"));
        drag(&mut ide, from, beside);
        assert!(ide.modals.form.is_none() && ide.editors.tabs.is_empty(), "neither moved nor opened");
        drag(&mut ide, beside, beside);
        assert_eq!((ide.editors.title(0).as_str(), ide.editors.tabs[0].preview), ("b.c", true));
    }
}
