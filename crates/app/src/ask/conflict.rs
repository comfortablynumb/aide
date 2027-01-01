//! Questions about merge conflicts: the passages that both sides changed,
//! from the editor or from the files selected in the Git window.

use super::text::{fenced, lines_label, lines_of, paragraphs, MOST_LINES};
use crate::conflicts::conflicts_in;
use crate::git::GitTab;
use crate::ide::{Focus, Ide};
use crate::util::count_of;
use aide_text::Rope;
use aide_vcs::{Conflict, FileState};
use std::ops::RangeInclusive;

const RULE: &str = "so that what both sides wanted is kept, and take the conflict marks out. Where the two contradict each other, ask me which one to keep.";

/// A file git could not merge.
struct InConflict {
    /// As shown: relative to the project.
    path: String,
    /// From the top folder of the repository, while git waits for it.
    inside: Option<String>,
    language: String,
    unsaved: bool,
    text: Option<Rope>,
    /// The ones asked about.
    conflicts: Vec<Conflict>,
    /// How many more there are in the file.
    others: usize,
}

/// The lines of a conflict with its marks, 1-based.
fn lines(conflict: &Conflict) -> RangeInclusive<usize> {
    conflict.start + 1..=conflict.end + 1
}

impl InConflict {
    /// A conflict with its marks, when there is room for its lines.
    fn code(&self, conflict: &Conflict, room: &mut usize) -> Option<String> {
        let wanted = lines(conflict);
        let count = wanted.end() - wanted.start() + 1;
        let code = self.text.as_ref().filter(|_| count <= *room).and_then(|text| lines_of(text, &wanted))?;
        *room -= count;
        Some(paragraphs([format!("In {}:", lines_label(&wanted)), fenced(&self.language, &code)]))
    }

    fn title(&self) -> String {
        let path = &self.path;
        let unsaved = if self.unsaved { ", with changes that are not saved yet," } else { "" };

        match self.conflicts.first() {
            Some(first) => format!(
                "`{path}`{unsaved} has {} between `{}` (the current version) and `{}` (the incoming one).",
                count_of(self.conflicts.len() + self.others, "merge conflict", "s"),
                first.current,
                first.incoming
            ),
            None => format!("`{path}`{unsaved} is in conflict, but has no marks: one side deleted the file, or it is no text."),
        }
    }

    fn describe(&self, room: &mut usize) -> String {
        let (mut shown, mut named) = (Vec::new(), Vec::new());

        for conflict in &self.conflicts {
            match self.code(conflict, room) {
                Some(code) => shown.push(code),
                None => named.push(lines_label(&lines(conflict))),
            }
        }

        let named = (!named.is_empty()).then(|| format!("In {}: too long to show here.", named.join(", ")));
        let others =
            (self.others > 0).then(|| format!("Leave {} of the file as it is.", if self.others == 1 { "the other conflict" } else { "every other conflict" }));
        let versions = self.inside.as_ref().map(|inside| {
            format!("`git show :1:{inside}` prints the version both sides started from, with `:2:` the current one and with `:3:` the incoming one.")
        });
        paragraphs([self.title()].into_iter().chain(shown).chain(named).chain(others).chain(versions))
    }
}

impl Ide {
    /// The files git could not merge among those selected in the tree of
    /// changes, from the top folder of the repository.
    pub(crate) fn selected_in_conflict(&self) -> Vec<String> {
        let key = self.vcs.ui.selected.as_ref().filter(|_| self.vcs.ui.tab == GitTab::Changes);
        let paths = key.map(|key| aide_vcs::paths_of(&self.vcs.status.entries, key)).unwrap_or_default();
        self.all_in_conflict().filter(|path| paths.iter().any(|selected| selected == path)).map(str::to_string).collect()
    }

    fn all_in_conflict(&self) -> impl Iterator<Item = &str> {
        self.vcs.status.entries.iter().filter(|entry| entry.staged == FileState::Conflicted).map(|entry| entry.path.as_str())
    }

    /// The file with its conflicts: of the open tab, or from disk.
    fn in_conflict(&self, path: &str) -> InConflict {
        let open = self.editors.find_path(path).and_then(|index| self.editors.document(index));
        let read = || self.services.fs.read_to_string(path).ok().map(|text| Rope::from_str(&text));
        let text = open.map(|document| document.rope().clone()).or_else(read);
        InConflict {
            path: self.shown_path(path),
            inside: self.repository_path(path).ok().filter(|inside| self.all_in_conflict().any(|path| path == inside)),
            language: open.and_then(|document| document.language.clone()).unwrap_or_default(),
            unsaved: open.is_some_and(|document| document.buffer().is_dirty()),
            conflicts: text.as_ref().map(conflicts_in).unwrap_or_default(),
            others: 0,
            text,
        }
    }

    /// The active file with the conflict at the caret, or with all of
    /// them when the caret is in none; `None` when it has none.
    fn active_in_conflict(&mut self) -> Option<InConflict> {
        self.refresh_conflicts();
        let path = self.editors.active_document()?.path.clone()?;
        let (at, mut file) = (self.conflict_at_caret(), self.in_conflict(&path));

        if let Some(conflict) = at.and_then(|at| file.conflicts.get(at).cloned()) {
            file.others = file.conflicts.len() - 1;
            file.conflicts = vec![conflict];
        }

        (!file.conflicts.is_empty() || file.inside.is_some()).then_some(file)
    }

    /// The files a question about conflicts is about: those selected in
    /// the Git window while it has the keyboard, else the open one, else
    /// all there are.
    fn conflicts_asked_about(&mut self) -> Vec<InConflict> {
        let selected = if self.focus == Focus::Panel("git".into()) { self.selected_in_conflict() } else { Vec::new() };
        let open = if selected.is_empty() { self.active_in_conflict() } else { None };
        let paths = if selected.is_empty() && open.is_none() { self.all_in_conflict().map(str::to_string).collect() } else { selected };
        let root = self.vcs.root.clone().unwrap_or_default();
        open.into_iter().chain(paths.iter().map(|inside| self.in_conflict(&format!("{root}/{inside}")))).collect()
    }

    /// Asks to resolve the conflict at the caret, those of the open file,
    /// or those of the files selected in the Git window.
    pub fn ask_to_resolve(&mut self) -> Result<(), String> {
        if self.merge_shown().is_some() {
            return Err("the agent works on the text of the file: choose Edit as Text first".to_string());
        }

        let files = self.conflicts_asked_about();

        if files.is_empty() {
            return Err("there is no merge conflict here".to_string());
        }

        let count: usize = files.iter().map(|file| file.conflicts.len().max(1)).sum();
        let stopped = self.vcs.operation.map(|operation| format!("Git stopped while {}.", operation.title().to_lowercase()));
        let rule = format!("Resolve {} {RULE}", if count == 1 { "it" } else { "them" });
        let mut room = MOST_LINES;
        let told: Vec<String> = files.iter().map(|file| file.describe(&mut room)).collect();
        self.hand_to_agent(&paragraphs(stopped.into_iter().chain(told).chain([rule])))
    }

    /// The same for the conflict `index` of the active file, which the
    /// caret goes to.
    pub(crate) fn ask_about_conflict(&mut self, index: usize) -> Result<(), String> {
        let start = self.active_conflicts().get(index).ok_or("there is no such conflict in this file")?.start;
        self.caret_to_line(start);
        self.ask_to_resolve()
    }
}
