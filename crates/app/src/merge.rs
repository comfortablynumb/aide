//! The merge view of a file with conflicts, in place of its text: the
//! current version, the result and the incoming one in three columns.
//! What each passage of the result takes is chosen with a click.

use crate::ide::{Focus, Ide};
use crate::tabs::DocId;
use crate::util::{count_of, rows_in, smallest_edit};
use aide_ui::{Key, KeyPress, Rect};
use aide_vcs::{ChunkKind, Merge3, MergeRow, MergeSide, Taken};

/// Files above this size are resolved in the text.
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Rows left above the passage that is gone to.
const MARGIN: usize = 3;
const COLUMN_STEP: isize = 8;

/// Where the parts of the view are in the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MergeRects {
    pub header: Rect,
    pub names: Rect,
    pub body: Rect,
}

/// The merge that is being made.
#[derive(Debug, Clone)]
pub struct MergeView {
    pub doc: DocId,
    pub merge: Merge3,
    pub rows: Vec<MergeRow>,
    /// What git calls the two sides.
    pub names: (String, String),
    pub scroll: usize,
    pub column: usize,
    /// The passage gone to last, which keys act on.
    pub at: Option<usize>,
    pub rects: MergeRects,
}

impl MergeView {
    fn first_row(&self, chunk: usize) -> usize {
        self.rows.partition_point(|row| row.chunk < chunk)
    }

    fn changed(&mut self) {
        self.rows = self.merge.rows();
    }

    fn scroll_by(&mut self, delta: isize, line: f32) {
        let end = self.rows.len().saturating_sub(rows_in(self.rects.body, line));
        self.scroll = self.scroll.saturating_add_signed(delta).min(end);
    }

    /// Goes to the next conflict that is open, or else to the next
    /// passage that was changed; after the last comes the first.
    fn go(&mut self, forward: bool) {
        let open = self.merge.open() > 0;
        let wanted = |index: &usize| {
            let chunk = &self.merge.chunks[*index];
            (open && chunk.taken == Taken::Open) || (!open && chunk.kind != ChunkKind::Same)
        };
        let found: Vec<usize> = (0..self.merge.chunks.len()).filter(wanted).collect();
        let next = match (forward, self.at) {
            (true, Some(at)) => found.iter().find(|index| **index > at).or(found.first()),
            (true, None) => found.first(),
            (false, at) => found.iter().rev().find(|index| at.is_some_and(|at| **index < at)).or(found.last()),
        };

        if let Some(next) = next.copied() {
            self.at = Some(next);
            self.scroll = self.first_row(next).saturating_sub(MARGIN);
        }
    }
}

impl Ide {
    /// The merge view, when it is on screen in place of the text.
    pub fn merge_shown(&self) -> Option<&MergeView> {
        let active = self.editors.active.and_then(|index| self.editors.tabs.get(index))?.doc;
        self.editors.merge.as_ref().filter(|view| view.doc == active && !self.editors_covered())
    }

    fn merge_mut(&mut self) -> Result<&mut MergeView, String> {
        self.request_redraw();
        self.editors.merge.as_mut().ok_or_else(|| "no file is shown in three columns".to_string())
    }

    /// Shows the active file, which git has conflicts for, in three columns.
    pub fn open_merge(&mut self) -> Result<(), String> {
        self.refresh_conflicts();
        let index = self.editors.active.ok_or("no file is open")?;
        let (doc, path) =
            (self.editors.tabs[index].doc, self.editors.document(index).and_then(|document| document.path.clone()).ok_or("the file has no name yet")?);
        let inside = self.repository_path(&path)?;
        let version = |stage: u8| self.git_at_root(&["show".to_string(), "--no-color".to_string(), format!(":{stage}:{inside}")], None);
        let missing = |_| "git has not both versions of this file: it is not in conflict, or one side deleted it".to_string();
        let (current, incoming) = (version(2).map_err(missing)?, version(3).map_err(missing)?);
        // Without a common text both sides added the file.
        let base = version(1).unwrap_or_default();

        if [&base, &current, &incoming].iter().any(|text| text.len() > MAX_BYTES || text.contains('\0')) {
            return Err("the file is binary, or too large for three columns".to_string());
        }

        let names = self.active_conflicts().first().map(|conflict| (conflict.current.clone(), conflict.incoming.clone()));
        let merge = Merge3::new(&base, &current, &incoming);
        let names = names.unwrap_or_else(|| ("current".to_string(), "incoming".to_string()));
        let mut view = MergeView { doc, rows: merge.rows(), merge, names, scroll: 0, column: 0, at: None, rects: MergeRects::default() };
        view.go(true);
        self.dismiss_assist();
        self.editors.merge = Some(view);
        self.focus = Focus::Editor;
        self.request_redraw();
        Ok(())
    }

    /// Goes back to the text, which stays as it was.
    pub fn close_merge(&mut self) {
        self.editors.merge = None;
        self.request_redraw();
    }

    pub fn go_to_merge_change(&mut self, forward: bool) -> Result<(), String> {
        self.merge_mut().map(|view| view.go(forward))
    }

    /// Adds a side to the result of a passage, or takes it out again.
    pub fn toggle_merge(&mut self, chunk: usize, side: MergeSide) -> Result<(), String> {
        let view = self.merge_mut()?;
        view.merge.toggle(chunk, side);
        view.at = Some(chunk);
        view.changed();
        Ok(())
    }

    pub fn take_merge(&mut self, chunk: usize, taken: Taken) -> Result<(), String> {
        let view = self.merge_mut()?;

        if view.merge.chunks.get(chunk).is_none_or(|chunk| chunk.kind == ChunkKind::Same) {
            return Err("there is no change with that number".to_string());
        }

        view.merge.take(chunk, taken);
        view.at = Some(chunk);
        view.changed();
        Ok(())
    }

    /// Decides the conflicts that are left for one side.
    pub fn take_open_merge(&mut self, taken: Taken) -> Result<(), String> {
        let view = self.merge_mut()?;
        view.merge.take_open(taken);
        view.changed();
        Ok(())
    }

    /// Puts the merged text into the file; conflicts that are left get
    /// their marks. Returns how many are left.
    pub fn merge_to_text(&mut self) -> Result<usize, String> {
        let view = self.merge_mut()?;
        let (doc, text, left) = (view.doc, view.merge.text((&view.names.0, &view.names.1)), view.merge.open());
        let index = self.editors.tabs.iter().position(|tab| tab.doc == doc).ok_or("the file was closed")?;
        let old = self.editors.document(index).ok_or("the file was closed")?.rope().to_string();

        if old != text {
            self.apply_edits_to_tab(index, vec![smallest_edit(&old, &text)]).map_err(|error| error.to_string())?;
        }

        self.editors.activate(index);
        self.close_merge();
        self.refresh_conflicts();
        self.set_status("The merged text is in the editor; it is not saved yet");
        Ok(left)
    }

    /// Saves the merged text and tells git that the file is resolved.
    pub fn finish_merge(&mut self) -> Result<(), String> {
        let left = self.merge_mut()?.merge.open();

        if left > 0 {
            self.go_to_merge_change(true)?;
            return Err(format!("{} to decide first", count_of(left, "conflict", "s")));
        }

        self.merge_to_text()?;
        self.mark_resolved()
    }

    /// Places the view in `area`; it goes away with its file.
    pub(crate) fn layout_merge(&mut self, mut area: Rect) {
        let (row, line) = (self.metrics.row, self.metrics.line);
        let tabs = &self.editors.tabs;

        if let Some(view) = self.editors.merge.take_if(|view| !tabs.iter().any(|tab| tab.doc == view.doc)) {
            drop(view);
        }

        if let Some(view) = &mut self.editors.merge {
            view.rects = MergeRects { header: area.take_top(row + 10.0), names: area.take_top(row + 2.0), body: area };
            view.scroll_by(0, line);
        }
    }

    pub(crate) fn scroll_merge(&mut self, delta: isize) {
        let line = self.metrics.line;

        if let Ok(view) = self.merge_mut() {
            view.scroll_by(delta, line);
        }
    }

    /// Keys of the view, which has no caret.
    pub(crate) fn merge_key(&mut self, press: &KeyPress) -> bool {
        let Some(view) = self.merge_shown().filter(|_| self.focus == Focus::Editor && !press.modifiers.is_command()) else {
            return false;
        };
        let (page, at) = (rows_in(view.rects.body, self.metrics.line).max(2) as isize - 1, view.at);
        let on = |ide: &mut Ide, act: fn(&mut Ide, usize) -> Result<(), String>| at.map_or(Ok(()), |at| act(ide, at));
        let scroll = |ide: &mut Ide, delta: isize| {
            ide.scroll_merge(delta);
            Ok(())
        };
        let done = match press.key {
            Key::Up => scroll(self, -1),
            Key::Down => scroll(self, 1),
            Key::PageUp => scroll(self, -page),
            Key::PageDown => scroll(self, page),
            Key::Home => scroll(self, isize::MIN),
            Key::End => scroll(self, isize::MAX),
            Key::Left => self.merge_mut().map(|view| view.column = view.column.saturating_add_signed(-COLUMN_STEP)),
            Key::Right => self.merge_mut().map(|view| view.column = view.column.saturating_add_signed(COLUMN_STEP)),
            Key::Char('n') => self.go_to_merge_change(true),
            Key::Char('p') => self.go_to_merge_change(false),
            Key::Char('c') => on(self, |ide, at| ide.toggle_merge(at, MergeSide::Current)),
            Key::Char('i') => on(self, |ide, at| ide.toggle_merge(at, MergeSide::Incoming)),
            Key::Char('x') => on(self, |ide, at| ide.take_merge(at, Taken::Base)),
            Key::Escape => {
                self.close_merge();
                Ok(())
            }
            Key::F(_) => return false,
            _ => Ok(()),
        };
        self.status_of(done);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use crate::target::Target;
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::{InputEvent, Modifiers, MouseButton, Point};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    const TEXT: &str = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\nc\nnew\n";

    fn ide() -> (Ide, Arc<MockProcessHost>) {
        let git = MockProcessHost::new()
            .installed("git")
            .on("git rev-parse", MockRun::ok("/w\n"))
            .on("git status", MockRun::ok("## main\nUU a.txt\n"))
            .on("git diff", MockRun::ok(""))
            .on("git add", MockRun::ok(""))
            .on("git show --no-color :1:a.txt", MockRun::ok("a\nb\nc\n"))
            .on("git show --no-color :2:a.txt", MockRun::ok("a\nours\nc\n"))
            .on("git show --no-color :3:a.txt", MockRun::ok("a\ntheirs\nc\nnew\n"));
        let git = Arc::new(git);
        let mut services = test_services_with(MemoryFs::new().with_file("/w/a.txt", TEXT).with_file("/w/b.txt", "b\n"), MockProcessHost::new());
        services.processes = git.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide.vcs_refresh();
        ide.tick();
        ide.run_command("merge.open", serde_json::Value::Null).unwrap();
        ide.paint();
        (ide, git)
    }

    fn click(ide: &mut Ide, target: Target) {
        let area = ide.scene.hits.iter().rev().find(|hit| hit.target == target).map(|hit| hit.rect).unwrap();
        let position = Point::new(area.x + 2.0, area.y + 2.0);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        ide.paint();
    }

    #[test]
    fn both_sides_are_taken_with_clicks_and_the_file_is_resolved() {
        let (mut ide, git) = ide();
        assert!(ide.scene.nodes.iter().any(|node| node.role == "merge") && ide.geometry.conflict_bar.is_none());
        assert!(ide.finish_merge().unwrap_err().starts_with("1 conflict to decide"));
        click(&mut ide, Target::MergeTake { chunk: 1, side: MergeSide::Incoming });
        click(&mut ide, Target::MergeTake { chunk: 1, side: MergeSide::Current });
        ide.finish_merge().unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "a\ntheirs\nours\nc\nnew\n");
        assert!(git.displayed_runs().contains(&"git add -- /w/a.txt".to_string()));
        assert!(ide.merge_shown().is_none());
    }

    #[test]
    fn the_view_has_no_caret_and_leaves_the_text_alone() {
        let (mut ide, _) = ide();
        let key = |ide: &mut Ide, key: Key| ide.handle_input(InputEvent::Key(KeyPress { key, modifiers: Modifiers::NONE, text: Some("z".into()) }));
        key(&mut ide, Key::Char('z'));
        key(&mut ide, Key::Char('x'));
        assert_eq!(ide.merge_shown().unwrap().merge.open(), 0, "neither version");
        key(&mut ide, Key::Char('c'));
        key(&mut ide, Key::Char('c'));
        ide.open_file("/w/b.txt").unwrap();
        ide.paint();
        assert!(ide.merge_shown().is_none(), "another file has its own text");
        ide.editors.activate(0);
        assert_eq!(ide.merge_to_text(), Ok(1));
        assert_eq!(ide.editors.document(0).unwrap().rope().to_string(), TEXT, "what is left has its marks again");
    }
}
