//! The Compare page: two texts side by side over the editor area, with a
//! tab of its own. A side is a file as it is in the editor (or on disk
//! when it is not open), what was last saved of it, or the clipboard.

use crate::ide::{Focus, Ide};
use crate::popup::{PopupAction, PopupItem, PopupMode};
use crate::services::Pick;
use crate::tabs::DocId;
use crate::util::rows_in;
use aide_text::Rope;
use aide_ui::{Key, KeyPress, Point, Rect};
use aide_vcs::{diff_rows, side_by_side, DiffRow, LineKind, SideRow};
use aide_workspace::{file_name_of, is_binary, FileSystem};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Texts above this size are not compared.
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Unchanged lines shown around a change when the rest is hidden.
const CONTEXT: usize = 3;
/// Rows left above the change that is gone to.
const MARGIN: usize = 3;
/// Columns that one press of Left or Right moves.
const COLUMN_STEP: usize = 8;
const PANEL: &str = "compare";

/// Where one side of the page comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Side {
    /// A file, with the changes that are not saved yet.
    File(String),
    /// The file as it is on disk.
    Saved(String),
    /// An earlier version of a file, kept at `stored`.
    Version { stored: String, name: String },
    /// A text that is no file: the clipboard, a side of a merge.
    Text { name: String, text: String },
}

impl Side {
    pub fn path(&self) -> Option<&str> {
        match self {
            Side::File(path) | Side::Saved(path) => Some(path),
            Side::Version { .. } | Side::Text { .. } => None,
        }
    }

    /// The short name, for the tab.
    fn name(&self) -> String {
        match self {
            Side::File(path) => file_name_of(path).to_string(),
            Side::Saved(path) => format!("{} (saved)", file_name_of(path)),
            Side::Version { .. } => "earlier".to_string(),
            Side::Text { name, .. } => name.clone(),
        }
    }

    /// What the page writes over the side.
    pub fn title(&self) -> String {
        match self {
            Side::File(path) => path.clone(),
            Side::Saved(path) => format!("{path} (as saved)"),
            Side::Version { name, .. } | Side::Text { name, .. } => name.clone(),
        }
    }
}

/// The text of a side before the comparison starts, which reads the
/// files that are not open.
enum Source {
    Open(Rope),
    Disk(String),
    Text(String),
}

impl Source {
    fn read(self, fs: &dyn FileSystem) -> Result<String, String> {
        let too_large = |bytes: usize| (bytes > MAX_BYTES).then(|| "The text is too large to compare here".to_string());

        match self {
            Source::Open(rope) => too_large(rope.len_bytes()).map_or_else(|| Ok(rope.to_string()), Err),
            Source::Text(text) => too_large(text.len()).map_or(Ok(text), Err),
            Source::Disk(path) => {
                let fail = |error: aide_workspace::WorkspaceError| format!("{path}: {error}");
                let stat = fs.stat(&path).map_err(fail)?;

                if let Some(note) = too_large(stat.len as usize) {
                    return Err(note);
                }

                let bytes = fs.read(&path).map_err(fail)?;

                if is_binary(&bytes) {
                    return Err(format!("{} is a binary file", file_name_of(&path)));
                }

                Ok(aide_workspace::decode(bytes).0)
            }
        }
    }
}

/// What the comparison found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comparison {
    pub rows: Vec<DiffRow>,
    pub sides: Vec<SideRow>,
    /// The first row of every group of changed lines.
    pub changes: Vec<usize>,
    pub added: usize,
    pub removed: usize,
    /// Said in place of the rows.
    pub note: Option<String>,
}

impl Comparison {
    fn noted(note: impl Into<String>) -> Self {
        Self { note: Some(note.into()), ..Self::default() }
    }

    fn of(old: &str, new: &str, context: Option<usize>) -> Self {
        let rows = diff_rows(old, new, context);
        let count = |kind: LineKind| rows.iter().filter(|row| row.kind == kind).count();
        let (added, removed) = (count(LineKind::Added), count(LineKind::Removed));

        if added + removed == 0 {
            return Self::noted("The two texts are the same");
        }

        let sides = side_by_side(&rows);
        let changed = |row: &SideRow| row.left != row.right;
        let changes = (0..sides.len()).filter(|at| changed(&sides[*at]) && (*at == 0 || !changed(&sides[at - 1]))).collect();
        Self { rows, sides, changes, added, removed, note: None }
    }

    /// The comparison as lines that start with `+`, `-` or a space.
    pub fn as_text(&self) -> String {
        let mark = |kind: LineKind| match kind {
            LineKind::Added => "+",
            LineKind::Removed => "-",
            LineKind::Same => " ",
            LineKind::Hunk => "",
        };
        let rows: String = self.rows.iter().map(|row| format!("{}{}\n", mark(row.kind), row.text)).collect();
        self.note.clone().unwrap_or(rows)
    }
}

/// What is compared, and where the reader is.
#[derive(Debug, Clone, PartialEq)]
pub struct Compared {
    pub left: Side,
    pub right: Side,
    pub found: Comparison,
    pub scroll: usize,
    /// Columns scrolled to the right.
    pub column: usize,
    /// The change gone to last (index into `found.changes`).
    pub at: Option<usize>,
    /// The open documents in the comparison, as they were then.
    seen: Vec<(DocId, u64)>,
}

impl Compared {
    pub fn title(&self) -> String {
        format!("{} \u{2194} {}", self.left.name(), self.right.name())
    }
}

/// Where the parts of the page are in the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CompareRects {
    pub header: Rect,
    /// The names of the two sides.
    pub names: Rect,
    pub body: Rect,
}

pub struct ComparePage {
    pub shown: bool,
    pub compared: Option<Compared>,
    /// Show only the changes and the lines around them.
    pub changes_only: bool,
    pub rects: CompareRects,
    /// The file that another one is being chosen for.
    base: Option<String>,
    picking: bool,
    /// The active file when the page was shown.
    tab: Option<DocId>,
    wanted: u64,
    inbox: Receiver<(u64, Comparison)>,
    outbox: Sender<(u64, Comparison)>,
}

impl Default for ComparePage {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            shown: false,
            compared: None,
            changes_only: false,
            rects: CompareRects::default(),
            base: None,
            picking: false,
            tab: None,
            wanted: 0,
            inbox,
            outbox,
        }
    }
}

impl Ide {
    /// The two sides in full, for the tooltip of the tab.
    pub(crate) fn compared_titles(&self) -> Option<String> {
        self.editors.compare.compared.as_ref().map(|compared| format!("{}\n{}", compared.left.title(), compared.right.title()))
    }

    /// Whether a page (Agent, Compare) lies over the editors.
    pub(crate) fn editors_covered(&self) -> bool {
        self.agent.page.shown || self.editors.compare.shown
    }

    fn active_doc(&self) -> Option<DocId> {
        self.editors.active.and_then(|index| self.editors.tabs.get(index)).map(|tab| tab.doc)
    }

    fn active_path(&self) -> Result<String, String> {
        self.editors.active_document().and_then(|document| document.path.clone()).ok_or_else(|| "no file is open".to_string())
    }

    /// Compares two sides and shows them.
    pub fn compare(&mut self, left: Side, right: Side) {
        let found = Comparison::noted("Comparing\u{2026}");
        self.editors.compare.compared = Some(Compared { left, right, found, scroll: 0, column: 0, at: None, seen: Vec::new() });
        self.show_compare();
        self.load_comparison();
    }

    /// Compares the active file, on the right, with `path`.
    pub fn compare_with(&mut self, path: &str) -> Result<(), String> {
        let base = self.active_path()?;
        self.compare(Side::File(path.to_string()), Side::File(base));
        Ok(())
    }

    /// Compares the file that another one was asked for with `path`.
    pub(crate) fn compare_chosen(&mut self, path: &str) -> Result<(), String> {
        let base = self.editors.compare.base.take().map_or_else(|| self.active_path(), Ok)?;
        self.compare(Side::File(path.to_string()), Side::File(base));
        Ok(())
    }

    pub fn compare_with_saved(&mut self) -> Result<(), String> {
        let path = self.active_path()?;
        self.compare(Side::Saved(path.clone()), Side::File(path));
        Ok(())
    }

    pub fn compare_with_clipboard(&mut self) -> Result<(), String> {
        let path = self.active_path()?;
        let text = self.services.clipboard.get().filter(|text| !text.is_empty()).ok_or("the clipboard holds no text")?;
        self.compare(Side::Text { name: "Clipboard".to_string(), text }, Side::File(path));
        Ok(())
    }

    /// Asks which file to compare `base` with.
    pub fn ask_compare(&mut self, base: Option<String>) -> Result<(), String> {
        let base = base.map_or_else(|| self.active_path(), Ok)?;

        if self.is_folder(&base) {
            return Err("only files can be compared; select a file".to_string());
        }

        self.editors.compare.base = Some(base);
        crate::commands::open_popup(self, PopupMode::Compare);
        Ok(())
    }

    /// The files offered to compare with: the open ones, those of the
    /// project that match, and any other.
    pub(crate) fn compare_items(&self, query: &str) -> Vec<PopupItem> {
        const LIMIT: usize = 40;
        let matches = |text: &str| aide_workspace::fuzzy_score(query, text).is_some();
        let open = (0..self.editors.tabs.len()).filter_map(|index| self.editors.document(index)?.path.clone()).filter(|path| matches(path));
        let project = self.workspace.iter().flat_map(|workspace| workspace.index.fuzzy_files(query, LIMIT)).map(|found| found.path);
        let mut paths: Vec<String> = Vec::new();

        for path in open.chain(project) {
            if self.editors.compare.base.as_ref() != Some(&path) && !paths.contains(&path) {
                paths.push(path);
            }
        }

        let item = |path: String| PopupItem { label: file_name_of(&path).to_string(), detail: path.clone(), action: PopupAction::Compare(path) };
        let other =
            PopupItem { label: "Another File...".into(), detail: "from any folder".into(), action: PopupAction::RunCommand("compare.choose_file".into()) };
        paths.into_iter().map(item).chain([other]).collect()
    }

    /// Asks for the other file with the system's dialog.
    pub fn choose_compare_file(&mut self) -> Result<(), String> {
        if self.editors.compare.base.is_none() {
            self.editors.compare.base = Some(self.active_path()?);
        }

        self.choose(Pick::File)?;
        self.editors.compare.picking = true;
        Ok(())
    }

    /// Whether the file the system's dialog was asked for is to be
    /// compared rather than opened.
    pub(crate) fn picked_to_compare(&mut self) -> bool {
        std::mem::take(&mut self.editors.compare.picking)
    }

    /// Shows the page again, brought up to date.
    pub fn show_compare(&mut self) {
        if self.editors.compare.compared.is_none() {
            return self.set_status("Nothing is being compared; use Compare With...");
        }

        self.agent.page.shown = false;
        self.editors.compare.shown = true;
        self.editors.compare.tab = self.active_doc();
        self.dismiss_assist();
        self.focus = Focus::Panel(PANEL.into());
        self.request_redraw();
    }

    /// Goes back to the files; the tab of the page stays.
    pub fn hide_compare(&mut self) {
        self.editors.compare.shown = false;

        if self.focus == Focus::Panel(PANEL.into()) {
            self.focus = Focus::Editor;
        }

        self.request_redraw();
    }

    pub fn close_compare(&mut self) {
        self.hide_compare();
        self.editors.compare.compared = None;
        // An answer still on its way is for nobody.
        self.editors.compare.wanted += 1;
    }

    pub fn swap_compared(&mut self) {
        if let Some(compared) = &mut self.editors.compare.compared {
            std::mem::swap(&mut compared.left, &mut compared.right);
            self.load_comparison();
        }
    }

    pub fn toggle_changes_only(&mut self) {
        self.editors.compare.changes_only = !self.editors.compare.changes_only;
        self.load_comparison();
    }

    fn source_of(&self, side: &Side) -> Source {
        match side {
            Side::Text { text, .. } => Source::Text(text.replace("\r\n", "\n")),
            Side::Saved(path) | Side::Version { stored: path, .. } => Source::Disk(path.clone()),
            Side::File(path) => match self.editors.find_path(path).and_then(|index| self.editors.document(index)) {
                Some(document) => Source::Open(document.rope().clone()),
                None => Source::Disk(path.clone()),
            },
        }
    }

    /// The versions of the open documents that are compared.
    fn compared_versions(&self, compared: &Compared) -> Vec<(DocId, u64)> {
        let version = |side: &Side| {
            let index = self.editors.find_path(side.path()?)?;
            Some((self.editors.tabs[index].doc, self.editors.document(index)?.buffer().version()))
        };
        [&compared.left, &compared.right].into_iter().filter_map(version).collect()
    }

    /// Compares again, in the background.
    fn load_comparison(&mut self) {
        let Some(compared) = &self.editors.compare.compared else {
            return;
        };
        let (left, right) = (self.source_of(&compared.left), self.source_of(&compared.right));
        let seen = self.compared_versions(compared);

        if let Some(compared) = &mut self.editors.compare.compared {
            compared.seen = seen;
        }

        self.editors.compare.wanted += 1;
        let (wanted, context) = (self.editors.compare.wanted, self.editors.compare.changes_only.then_some(CONTEXT));
        let (fs, outbox, waker) = (self.services.fs.clone(), self.editors.compare.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let texts = left.read(fs.as_ref()).and_then(|left| Ok((left, right.read(fs.as_ref())?)));
            let found = texts.map_or_else(Comparison::noted, |(left, right)| Comparison::of(&left, &right, context));
            let _ = outbox.send((wanted, found));
            waker();
        }));
        self.request_redraw();
    }

    pub(crate) fn drain_compare(&mut self) {
        while let Ok((wanted, found)) = self.editors.compare.inbox.try_recv() {
            if let Some(compared) = self.editors.compare.compared.as_mut().filter(|_| wanted == self.editors.compare.wanted) {
                compared.at = None;
                compared.found = found;
                self.request_redraw();
            }
        }
    }

    /// The page gives way when the keyboard goes to the editor or a file
    /// is opened from elsewhere, and follows changes of the open files.
    pub(crate) fn layout_compare(&mut self, mut area: Rect) {
        if !self.editors.compare.shown {
            return;
        }

        let left = self.active_doc() != self.editors.compare.tab && self.focus != Focus::Panel(PANEL.into());

        if self.focus == Focus::Editor || self.agent.page.shown || left {
            self.editors.compare.shown = false;
            return;
        }

        if self.editors.compare.compared.as_ref().is_some_and(|compared| self.compared_versions(compared) != compared.seen) {
            self.load_comparison();
        }

        let row = self.metrics.row;
        self.editors.compare.rects = CompareRects { header: area.take_top(row + 10.0), names: area.take_top(row + 2.0), body: area };
        self.scroll_compare(0);
    }

    pub(crate) fn scroll_compare(&mut self, delta: isize) {
        let visible = rows_in(self.editors.compare.rects.body, self.metrics.line);

        if let Some(compared) = &mut self.editors.compare.compared {
            let end = compared.found.sides.len().saturating_sub(visible);
            compared.scroll = compared.scroll.saturating_add_signed(delta).min(end);
        }
    }

    /// Goes to the change after the one gone to last, or before it.
    pub fn go_to_compared_change(&mut self, forward: bool) {
        let Some(compared) = &mut self.editors.compare.compared else {
            return;
        };
        let changes = &compared.found.changes;
        let next = match (compared.at, forward) {
            (Some(at), true) => at + 1,
            (Some(at), false) => at.saturating_sub(1),
            (None, true) => changes.partition_point(|start| *start < compared.scroll),
            (None, false) => changes.partition_point(|start| *start < compared.scroll).saturating_sub(1),
        };

        if let Some(start) = changes.get(next) {
            compared.at = Some(next);
            compared.scroll = start.saturating_sub(MARGIN);
        }

        self.request_redraw();
    }

    /// Keys of the page.
    pub(crate) fn compare_key(&mut self, press: &KeyPress) -> bool {
        if !self.editors.compare.shown || self.focus != Focus::Panel(PANEL.into()) || press.modifiers.is_command() {
            return false;
        }

        let page = rows_in(self.editors.compare.rects.body, self.metrics.line).max(2) as isize - 1;

        match press.key {
            Key::Up => self.scroll_compare(-1),
            Key::Down => self.scroll_compare(1),
            Key::PageUp => self.scroll_compare(-page),
            Key::PageDown => self.scroll_compare(page),
            Key::Home => self.scroll_compare(isize::MIN),
            Key::End => self.scroll_compare(isize::MAX),
            Key::Left => self.move_compare_column(-(COLUMN_STEP as isize)),
            Key::Right => self.move_compare_column(COLUMN_STEP as isize),
            Key::Char('n') => self.go_to_compared_change(true),
            Key::Char('p') => self.go_to_compared_change(false),
            Key::Escape => self.hide_compare(),
            _ => return false,
        }

        self.request_redraw();
        true
    }

    fn move_compare_column(&mut self, delta: isize) {
        if let Some(compared) = &mut self.editors.compare.compared {
            compared.column = compared.column.saturating_add_signed(delta);
        }
    }

    /// A press on the page takes the keyboard there; a double click
    /// opens the file of that side at the line.
    pub(crate) fn click_compare(&mut self, position: Point, clicks: u8) {
        self.focus = Focus::Panel(PANEL.into());

        if clicks < 2 {
            return;
        }

        if let Some((path, line)) = self.compared_line_at(position) {
            if let Err(error) = self.open_location(&crate::run::Location { path, line, column: 1 }) {
                self.set_status(error.to_string());
            }
        }
    }

    fn compared_line_at(&self, position: Point) -> Option<(String, usize)> {
        let (body, compared) = (self.editors.compare.rects.body, self.editors.compare.compared.as_ref()?);
        let row = ((position.y - body.y) / self.metrics.line).floor().max(0.0) as usize + compared.scroll;
        let (sides, on_right) = (compared.found.sides.get(row)?, position.x > body.x + body.w / 2.0);
        let (side, index) = if on_right { (&compared.right, sides.right?) } else { (&compared.left, sides.left?) };
        let line = &compared.found.rows[index];
        Some((side.path()?.to_string(), if on_right { line.new_line? } else { line.old_line? }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use crate::target::Target;
    use aide_editor::EditorAction;
    use aide_ui::{InputEvent, Modifiers, MouseButton};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let old: String = (1..=80).map(|n| format!("line {n}\n")).collect();
        let new = old.replace("line 2\n", "line two\n").replace("line 70\n", "line 70\nmore\n");
        let fs = MemoryFs::new().with_file("/w/a.txt", &old).with_file("/w/b.txt", &new).with_file("/w/c.bin", "\0\u{1}\0\u{2}");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/b.txt").unwrap();
        ide
    }

    fn settle(ide: &mut Ide) -> &Compared {
        ide.tick();
        ide.paint();
        ide.editors.compare.compared.as_ref().unwrap()
    }

    fn key(ide: &mut Ide, key: Key) {
        ide.handle_input(InputEvent::Key(KeyPress { key, modifiers: Modifiers::NONE, text: None }));
    }

    #[test]
    fn another_file_is_chosen_and_shown_beside_the_active_one() {
        let mut ide = ide();
        ide.run_command("compare.ask", serde_json::Value::Null).unwrap();
        assert!(!ide.popup.as_ref().unwrap().items.iter().any(|item| item.label == "b.txt"), "not with itself");
        ide.popup.as_mut().unwrap().query = "a.txt".into();
        crate::commands::refresh_popup(&mut ide);
        ide.choose_popup_item();
        let compared = settle(&mut ide);
        assert_eq!((compared.title().as_str(), compared.found.added, compared.found.removed), ("a.txt \u{2194} b.txt", 2, 1));
        assert_eq!(compared.found.changes, [1, 70]);
        assert!(ide.editors.compare.shown && ide.scene.nodes.iter().any(|node| node.label == "a.txt \u{2194} b.txt"));
        key(&mut ide, Key::Char('n'));
        key(&mut ide, Key::Char('n'));
        assert_eq!(settle(&mut ide).at, Some(1));
        ide.swap_compared();
        assert_eq!((settle(&mut ide).found.added, ide.editors.compare.compared.as_ref().unwrap().left.name().as_str()), (1, "b.txt"));
        key(&mut ide, Key::Escape);
        ide.paint();
        assert!(!ide.editors.compare.shown && ide.focus == Focus::Editor && ide.editors.compare.compared.is_some());
    }

    #[test]
    fn a_double_click_opens_the_file_at_the_line() {
        let mut ide = ide();
        ide.compare_with("/w/a.txt").unwrap();
        settle(&mut ide);
        let body = ide.editors.compare.rects.body;
        let position = Point::new(body.x + 40.0, body.y + ide.metrics.line * 4.5);
        assert_eq!(ide.scene.hit_test(position).map(|hit| hit.target.clone()), Some(Target::ComparePage));
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 2, modifiers: Modifiers::NONE });
        ide.paint();
        let caret = ide.editors.active_view().unwrap().selections.primary().head;
        assert_eq!((ide.editors.title(ide.editors.active.unwrap()).as_str(), caret, ide.editors.compare.shown), ("a.txt", 28, false), "line 5");
    }

    #[test]
    fn what_is_typed_is_compared_with_what_is_saved() {
        let mut ide = ide();
        ide.compare_with_saved().unwrap();
        assert_eq!(settle(&mut ide).found.note.as_deref(), Some("The two texts are the same"));
        ide.edit(EditorAction::Insert("new\n".into()));
        ide.paint();
        assert_eq!(settle(&mut ide).found.as_text().lines().next(), Some("+new"), "it follows the text");
        assert!(ide.compare_with_clipboard().is_err());
        ide.services.clipboard.set("line 1\r\n");
        ide.compare_with_clipboard().unwrap();
        ide.toggle_changes_only();
        assert_eq!(settle(&mut ide).found.removed, 0);
        ide.compare_with("/w/c.bin").unwrap();
        assert_eq!(settle(&mut ide).found.note.as_deref(), Some("c.bin is a binary file"));
        ide.close_compare();
        ide.paint();
        assert!(!ide.scene.hits.iter().any(|hit| hit.target == Target::CompareTab));
    }
}
