//! Resolving merge conflicts in the editor: the two versions are tinted,
//! each can be taken with a button, and a bar over the text goes from one
//! conflict to the next and tells git when all are resolved.

use crate::compare::Side;
use crate::ide::Ide;
use crate::tabs::DocId;
use crate::util::count_of;
use aide_text::{Edit, Rope, RopeExt, Selection, SelectionSet};
use aide_vcs::{find_conflicts, Conflict, FileState, Keep};
use std::collections::BTreeMap;
use std::ops::Range;

/// Texts above this size are looked at when they are opened, and after
/// each change only when they had a conflict or git says so.
const SMALL: usize = 256 * 1024;
const MARK: usize = 7;

/// The conflicts of one version of a document.
#[derive(Debug, Default)]
struct Found {
    version: u64,
    conflicts: Vec<Conflict>,
    /// It had a conflict at some time, which Undo can bring back.
    ever: bool,
}

/// The conflicts of the documents in view.
#[derive(Debug, Default)]
pub struct Conflicts(BTreeMap<DocId, Found>);

impl Conflicts {
    pub fn of(&self, doc: DocId) -> &[Conflict] {
        self.0.get(&doc).map_or(&[], |found| &found.conflicts)
    }
}

/// What the bar over the text says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictState {
    /// So many are left.
    Open(usize),
    /// None is left, and git was not told yet.
    Resolved,
}

/// Whether seven `<` stand in a row anywhere. Much cheaper than reading
/// line by line, and nearly always the end of it.
fn may_have_conflict(rope: &Rope) -> bool {
    let mut run = 0;

    for byte in rope.chunks().flat_map(str::bytes) {
        run = if byte == b'<' { run + 1 } else { 0 };

        if run == MARK {
            return true;
        }
    }

    false
}

fn conflicts_in(rope: &Rope) -> Vec<Conflict> {
    if !may_have_conflict(rope) {
        return Vec::new();
    }

    find_conflicts((0..rope.line_count()).map(|line| rope.line_text(line)))
}

/// The text of whole lines, their breaks included.
fn text_of(rope: &Rope, lines: Range<usize>) -> String {
    rope.slice(line_offset(rope, lines.start)..line_offset(rope, lines.end)).to_string()
}

/// Where a line starts, or the end of the text for the one after the last.
fn line_offset(rope: &Rope, line: usize) -> usize {
    if line < rope.line_count() {
        rope.line_start(line)
    } else {
        rope.len_chars()
    }
}

fn edit_of(rope: &Rope, conflict: &Conflict, keep: Keep) -> Edit {
    let text: String = conflict.kept(keep).into_iter().map(|lines| text_of(rope, lines)).collect();
    Edit::new(line_offset(rope, conflict.start), line_offset(rope, conflict.end + 1), text)
}

fn name_of(keep: Keep) -> &'static str {
    match keep {
        Keep::Current => "the current version",
        Keep::Incoming => "the incoming version",
        Keep::Both => "both versions",
    }
}

impl Ide {
    /// Looks for conflicts in the documents in view whose text changed.
    pub(crate) fn refresh_conflicts(&mut self) {
        let split = self.editors.split.map(|split| split.other);

        for index in self.editors.active.into_iter().chain(split) {
            self.refresh_conflicts_of(index);
        }

        let open: Vec<DocId> = self.editors.tabs.iter().map(|tab| tab.doc).collect();
        self.editors.conflicts.0.retain(|doc, _| open.contains(doc));
    }

    fn refresh_conflicts_of(&mut self, index: usize) {
        let Some((doc, document)) = self.editors.tabs.get(index).map(|tab| tab.doc).zip(self.editors.document(index)) else {
            return;
        };
        let version = document.buffer().version();
        let known = self.editors.conflicts.0.get(&doc);

        if known.is_some_and(|known| known.version == version) {
            return;
        }

        let rope = document.rope();
        let ever = known.is_some_and(|known| known.ever);
        let looks = known.is_none() || ever || rope.len_bytes() < SMALL || self.git_has_conflict(index);
        let conflicts = if looks { conflicts_in(rope) } else { Vec::new() };
        let ever = ever || !conflicts.is_empty();
        self.editors.conflicts.0.insert(doc, Found { version, conflicts, ever });
    }

    /// Whether git waits for the conflicts of the file to be resolved.
    fn git_has_conflict(&self, index: usize) -> bool {
        let path = self.editors.document(index).and_then(|document| document.path.as_deref());
        let inside = path.zip(self.vcs.root.as_deref()).and_then(|(path, root)| path.strip_prefix(root)?.strip_prefix('/'));
        inside.is_some_and(|inside| self.vcs.status.entries.iter().any(|entry| entry.path == inside && entry.staged == FileState::Conflicted))
    }

    /// The conflicts of the active file.
    pub fn active_conflicts(&self) -> &[Conflict] {
        let doc = self.editors.active.and_then(|index| self.editors.tabs.get(index)).map(|tab| tab.doc);
        doc.map_or(&[], |doc| self.editors.conflicts.of(doc))
    }

    /// What the bar says about the active file; `None` hides it.
    pub fn conflict_state(&self) -> Option<ConflictState> {
        match self.active_conflicts().len() {
            0 => self.editors.active.filter(|index| self.git_has_conflict(*index)).map(|_| ConflictState::Resolved),
            left => Some(ConflictState::Open(left)),
        }
    }

    /// Index of the conflict the caret is in.
    pub fn conflict_at_caret(&self) -> Option<usize> {
        let line = self.caret_line();
        self.active_conflicts().iter().position(|conflict| conflict.contains(line))
    }

    /// Puts the caret on the next conflict, or the one before; after the
    /// last one comes the first.
    pub fn go_to_conflict(&mut self, forward: bool) -> Result<(), String> {
        self.refresh_conflicts();
        let (line, found) = (self.caret_line(), self.active_conflicts());
        let next = match forward {
            true => found.iter().find(|conflict| conflict.start > line).or(found.first()),
            false => found.iter().rev().find(|conflict| conflict.end < line).or(found.last()),
        };
        let start = next.ok_or("there is no conflict in this file")?.start;

        if let Some((document, view)) = self.editors.active_pair_mut() {
            view.selections = SelectionSet::single(Selection::cursor(document.rope().line_start(start)));
            view.center_cursor(document.rope());
        }

        self.request_redraw();
        Ok(())
    }

    /// Resolves the conflict the caret is in and goes on to the next. With
    /// the caret elsewhere it only goes to one, so that nothing is decided
    /// about a passage that was not seen.
    pub fn resolve_at_caret(&mut self, keep: Keep) -> Result<(), String> {
        self.refresh_conflicts();
        let Some(index) = self.conflict_at_caret() else {
            self.go_to_conflict(true)?;
            self.set_status(format!("This is the next conflict; choose again to keep {}", name_of(keep)));
            return Ok(());
        };
        self.resolve_conflict(index, keep)?;

        if !self.active_conflicts().is_empty() {
            self.go_to_conflict(true)?;
        }

        Ok(())
    }

    /// Keeps one version, or both, of the conflict `index` of the active file.
    pub fn resolve_conflict(&mut self, index: usize, keep: Keep) -> Result<(), String> {
        self.refresh_conflicts();
        let conflict = self.active_conflicts().get(index).cloned().ok_or("there is no such conflict in this file")?;
        self.resolve(&[conflict], keep)
    }

    /// Resolves every conflict of the active file the same way.
    pub fn resolve_all_conflicts(&mut self, keep: Keep) -> Result<(), String> {
        self.refresh_conflicts();
        let conflicts = self.active_conflicts().to_vec();

        if conflicts.is_empty() {
            return Err("there is no conflict in this file".to_string());
        }

        self.resolve(&conflicts, keep)
    }

    fn resolve(&mut self, conflicts: &[Conflict], keep: Keep) -> Result<(), String> {
        let index = self.editors.active.ok_or("no file is open")?;
        let rope = self.editors.document(index).ok_or("no file is open")?.rope();
        let edits = conflicts.iter().map(|conflict| edit_of(rope, conflict, keep)).collect();
        self.apply_edits_to_tab(index, edits).map_err(|error| error.to_string())?;
        self.refresh_conflicts();
        let left = match self.active_conflicts().len() {
            0 => "no conflict is left in this file".to_string(),
            left => format!("{} left", count_of(left, "conflict", "s")),
        };
        self.set_status(format!("Kept {}; {left}", name_of(keep)));
        Ok(())
    }

    /// Saves the active file and tells git that its conflicts are resolved.
    pub fn mark_resolved(&mut self) -> Result<(), String> {
        self.refresh_conflicts();
        let index = self.editors.active.ok_or("no file is open")?;
        let left = self.active_conflicts().len();

        if left > 0 {
            return Err(format!("{} left in this file", count_of(left, "conflict", "s")));
        }

        let path = self.editors.document(index).and_then(|document| document.path.clone()).ok_or("the file has no name yet")?;
        self.save_tab(index).map_err(|error| error.to_string())?;
        self.git_change(&["add".to_string(), "--".to_string(), path])?;
        self.set_status("Marked as resolved; commit when every file is");
        Ok(())
    }

    /// Shows the file as it would be with every current version beside
    /// the one with every incoming version.
    pub fn compare_conflict_sides(&mut self) -> Result<(), String> {
        self.refresh_conflicts();
        let conflicts = self.active_conflicts();
        let first = conflicts.first().ok_or("there is no conflict in this file")?;
        let rope = self.editors.active_document().ok_or("no file is open")?.rope();
        let side = |keep: Keep, title: &str, label: &str| {
            let mut whole = rope.clone();

            for conflict in conflicts.iter().rev() {
                let edit = edit_of(rope, conflict, keep);
                whole.remove(edit.start..edit.end);
                whole.insert(edit.start, &edit.text);
            }

            Side::Text { name: format!("{title} ({label})"), text: whole.to_string() }
        };
        let (current, incoming) = (side(Keep::Current, "Current", &first.current), side(Keep::Incoming, "Incoming", &first.incoming));
        self.compare(current, incoming);
        Ok(())
    }

    /// The versions of each conflict of the active file as text.
    pub(crate) fn conflict_texts(&self) -> Vec<(Conflict, String, String)> {
        let Some(document) = self.editors.active_document() else {
            return Vec::new();
        };
        let texts = |conflict: &Conflict| {
            let of = |lines| text_of(document.rope(), lines);
            (conflict.clone(), of(conflict.current_lines()), of(conflict.incoming_lines()))
        };
        self.active_conflicts().iter().map(texts).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use crate::target::Target;
    use aide_editor::EditorAction;
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::{InputEvent, Modifiers, MouseButton, Point};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    const TEXT: &str = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\nb\n<<<<<<< HEAD\n=======\nmore\n>>>>>>> topic\n";

    fn ide() -> (Ide, Arc<MockProcessHost>) {
        let git = MockProcessHost::new()
            .installed("git")
            .on("git rev-parse", MockRun::ok("/w\n"))
            .on("git status", MockRun::ok("## main\nUU a.txt\n"))
            .on("git diff", MockRun::ok(""))
            .on("git add", MockRun::ok(""));
        let git = Arc::new(git);
        let mut services = test_services_with(MemoryFs::new().with_file("/w/a.txt", TEXT), MockProcessHost::new());
        services.processes = git.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide.tick();
        ide.paint();
        (ide, git)
    }

    fn text(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().buffer().text()
    }

    #[test]
    fn conflicts_are_taken_one_after_another() {
        let (mut ide, _) = ide();
        assert_eq!(ide.conflict_state(), Some(ConflictState::Open(2)));
        assert!(ide.scene.nodes.iter().any(|node| node.label == "2 merge conflicts in this file"));
        ide.resolve_at_caret(Keep::Incoming).unwrap();
        assert_eq!((text(&ide).as_str(), ide.conflict_at_caret()), (TEXT, Some(0)), "the first one is only shown");
        ide.resolve_at_caret(Keep::Both).unwrap();
        assert_eq!((text(&ide).starts_with("a\nours\ntheirs\nb\n<<<"), ide.conflict_at_caret()), (true, Some(0)));
        ide.resolve_at_caret(Keep::Incoming).unwrap();
        assert_eq!(text(&ide), "a\nours\ntheirs\nb\nmore\n");
        ide.paint();
        assert!(ide.scene.nodes.iter().any(|node| node.label.starts_with("All conflicts of this file are resolved")));
        ide.edit(EditorAction::Undo);
        ide.paint();
        assert_eq!(ide.conflict_state(), Some(ConflictState::Open(1)), "Undo brings it back");
        assert!(ide.mark_resolved().is_err());
    }

    #[test]
    fn the_file_is_saved_and_given_to_git_when_all_are_resolved() {
        let (mut ide, git) = ide();
        ide.resolve_all_conflicts(Keep::Current).unwrap();
        ide.mark_resolved().unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "a\nours\nb\n");
        assert!(git.displayed_runs().contains(&"git add -- /w/a.txt".to_string()), "{:?}", git.displayed_runs());
    }

    #[test]
    fn the_buttons_beside_a_conflict_take_its_versions() {
        let (mut ide, _) = ide();
        let wanted = Target::Conflict { index: 1, keep: Keep::Incoming };
        let button = ide.scene.hits.iter().find(|hit| hit.target == wanted).map(|hit| hit.rect).unwrap();
        let position = Point::new(button.x + 3.0, button.y + 3.0);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        assert!(text(&ide).ends_with("b\nmore\n") && ide.active_conflicts().len() == 1);
    }

    #[test]
    fn the_whole_versions_are_compared() {
        let (mut ide, _) = ide();
        ide.compare_conflict_sides().unwrap();
        ide.tick();
        let compared = ide.editors.compare.compared.as_ref().unwrap();
        assert_eq!((compared.title().as_str(), compared.found.added, compared.found.removed), ("Current (HEAD) \u{2194} Incoming (topic)", 2, 1));
    }
}
