use aide_editor::{Document, View};
use aide_text::{Change, Selection};
use aide_workspace::file_name_of;
use std::collections::BTreeMap;

pub type DocId = u64;

/// An editor tab: one view onto a document.
pub struct Tab {
    pub doc: DocId,
    pub view: View,
    /// Kept before the others, and open when many are closed at once.
    pub pinned: bool,
    /// The next file looked at takes its place.
    pub preview: bool,
}

/// A second editor pane beside the active one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    /// Tab shown in the pane without keyboard focus.
    pub other: usize,
    /// The active tab is in the right pane.
    pub active_on_right: bool,
}

/// Open documents and the tabs showing them. Two tabs can show the same
/// document, each with its own carets and scroll position.
#[derive(Default)]
pub struct Editors {
    pub(crate) documents: BTreeMap<DocId, Document>,
    /// The rendered views of Markdown files.
    pub(crate) previews: crate::markdown::Previews,
    /// Background parsing of the large documents.
    pub(crate) syntax: crate::syntax::SyntaxJobs,
    /// Files of the open documents that were written outside AIDE.
    pub(crate) disk: crate::disk::DiskWatch,
    /// Earlier versions of the files.
    pub(crate) versions: crate::local_history::LocalHistory,
    /// The snippets offered in the documents.
    pub(crate) snippets: crate::snippets::Snippets,
    /// Two texts side by side, over the editors.
    pub(crate) compare: crate::compare::ComparePage,
    /// Merge conflicts of the documents in view.
    pub(crate) conflicts: crate::conflicts::Conflicts,
    /// The file shown in three columns to resolve its conflicts.
    pub(crate) merge: Option<crate::merge::MergeView>,
    /// The images of the tabs in view.
    pub(crate) pictures: crate::pictures::Pictures,
    /// The file in small, beside the scroll bar.
    pub(crate) minimap: crate::minimap::Minimap,
    /// The blocks around what the panes show.
    pub(crate) outlines: crate::outline::Outlines,
    /// Copies of the unsaved text, for after a crash.
    pub(crate) recovery: crate::recovery::Recovery,
    /// What follows a file that was renamed or moved.
    pub(crate) moves: crate::file_moves::FileMoves,
    pub tabs: Vec<Tab>,
    pub active: Option<usize>,
    pub split: Option<Split>,
    next_id: DocId,
}

impl Editors {
    /// Adds a document in a new tab and activates it.
    pub fn open(&mut self, document: Document) -> usize {
        self.next_id += 1;
        self.documents.insert(self.next_id, document);
        self.tabs.push(Tab { doc: self.next_id, view: View::default(), pinned: false, preview: false });
        self.active = Some(self.tabs.len() - 1);
        self.tabs.len() - 1
    }

    /// Index of a tab showing `path`, if it is open; the active tab wins.
    pub fn find_path(&self, path: &str) -> Option<usize> {
        let shows = |index: &usize| self.document(*index).and_then(|doc| doc.path.as_deref()) == Some(path);
        self.active.filter(shows).or_else(|| (0..self.tabs.len()).find(shows))
    }

    /// Makes a tab the active one. Activating the tab of the other pane
    /// moves the focus there instead of showing it twice.
    pub fn activate(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }

        if let (Some(split), Some(active)) = (&mut self.split, self.active) {
            if split.other == index {
                split.other = active;
                split.active_on_right = !split.active_on_right;
            }
        }

        self.active = Some(index);
    }

    /// Opens a second pane on the right showing the active document, and
    /// moves the focus to it. False when there is nothing to split.
    pub fn split_right(&mut self) -> bool {
        let Some(active) = self.active.filter(|_| self.split.is_none()) else {
            return false;
        };
        let twin = Tab { doc: self.tabs[active].doc, view: self.tabs[active].view.clone(), pinned: false, preview: false };
        self.tabs.push(twin);
        self.split = Some(Split { other: active, active_on_right: true });
        self.active = Some(self.tabs.len() - 1);
        true
    }

    /// Moves the focus to the other pane.
    pub fn focus_other_pane(&mut self) {
        if let Some(split) = self.split {
            self.activate(split.other);
        }
    }

    /// Closes tabs that only existed to show a file a second time and are
    /// no longer in either pane.
    pub fn drop_stale_twins(&mut self) {
        let shown = |editors: &Self, index: usize| editors.active == Some(index) || editors.split.is_some_and(|split| split.other == index);

        while let Some(stale) = (0..self.tabs.len()).rev().find(|index| self.shares_document(*index) && !shown(self, *index)) {
            self.close(stale);
        }
    }

    /// True if another tab shows the document of tab `index`.
    pub fn shares_document(&self, index: usize) -> bool {
        let doc = self.tabs.get(index).map(|tab| tab.doc);
        self.tabs.iter().filter(|tab| Some(tab.doc) == doc).count() > 1
    }

    /// One tab per open document.
    pub fn document_tabs(&self) -> Vec<usize> {
        (0..self.tabs.len()).filter(|index| !self.tabs[..*index].iter().any(|earlier| earlier.doc == self.tabs[*index].doc)).collect()
    }

    /// Keeps the carets of every tab inside its document, which another
    /// tab on the same document may have shortened.
    pub fn clamp_views(&mut self) {
        for tab in &mut self.tabs {
            if let Some(document) = self.documents.get(&tab.doc) {
                let len = document.rope().len_chars();

                if tab.view.selections.items().iter().any(|selection| selection.end() > len) {
                    tab.view.selections = tab.view.selections.clamped(len);
                }
            }
        }
    }

    pub fn document(&self, index: usize) -> Option<&Document> {
        self.tabs.get(index).and_then(|tab| self.documents.get(&tab.doc))
    }

    /// Document and view of a tab, borrowed together for editing.
    pub fn pair_mut(&mut self, index: usize) -> Option<(&mut Document, &mut View)> {
        let tab = self.tabs.get_mut(index)?;
        let document = self.documents.get_mut(&tab.doc)?;
        Some((document, &mut tab.view))
    }

    /// Edits a document through tab `index`; the carets of other tabs on
    /// the same document move along with the text.
    pub fn edit_with<R>(&mut self, index: usize, edit: impl FnOnce(&mut Document, &mut View) -> R) -> Option<R> {
        let doc = self.tabs.get(index)?.doc;
        let document = self.documents.get_mut(&doc)?;
        let before = document.pending_changes().len();
        let result = edit(document, &mut self.tabs[index].view);
        let changes = &document.pending_changes()[before.min(document.pending_changes().len())..];
        let twins = self.tabs.iter_mut().enumerate().filter(|(other, tab)| *other != index && tab.doc == doc);

        for (_, tab) in twins {
            tab.view.follow(changes);
            tab.view.selections = tab.view.selections.map(|selection| Selection::new(follow(selection.anchor, changes), follow(selection.head, changes)));
        }

        Some(result)
    }

    pub fn active_pair_mut(&mut self) -> Option<(&mut Document, &mut View)> {
        self.pair_mut(self.active?)
    }

    pub fn active_document(&self) -> Option<&Document> {
        self.document(self.active?)
    }

    pub fn active_view(&self) -> Option<&View> {
        self.tabs.get(self.active?).map(|tab| &tab.view)
    }

    pub(crate) fn document_by_id_mut(&mut self, id: DocId) -> Option<&mut Document> {
        self.documents.get_mut(&id)
    }

    pub fn documents(&self) -> impl Iterator<Item = &Document> {
        self.documents.values()
    }

    pub fn documents_mut(&mut self) -> impl Iterator<Item = &mut Document> {
        self.documents.values_mut()
    }

    /// Closes a tab and picks the neighbour as the new active tab.
    pub fn close(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }

        let tab = self.tabs.remove(index);

        if !self.tabs.iter().any(|other| other.doc == tab.doc) {
            self.documents.remove(&tab.doc);
        }

        self.active = next_active(self.active, index, self.tabs.len());
        self.split = self.split.and_then(|split| split_after_close(split, index)).filter(|split| Some(split.other) != self.active);
    }

    /// Tab title: file name, or `untitled` for a buffer without a path.
    pub fn title(&self, index: usize) -> String {
        self.document(index).and_then(|doc| doc.path.as_deref()).map(|path| file_name_of(path).to_string()).unwrap_or_else(|| "untitled".to_string())
    }
}

/// Where a text offset ends up after `changes`.
fn follow(offset: usize, changes: &[Change]) -> usize {
    changes.iter().fold(offset, |offset, change| {
        if offset <= change.start_char {
            offset
        } else if offset >= change.old_end_char {
            offset + change.new_end_char - change.old_end_char
        } else {
            change.new_end_char
        }
    })
}

/// The split once tab `closed` is gone: closing the other pane's tab ends it.
fn split_after_close(split: Split, closed: usize) -> Option<Split> {
    match closed.cmp(&split.other) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => Some(Split { other: split.other - 1, ..split }),
        std::cmp::Ordering::Greater => Some(split),
    }
}

fn next_active(active: Option<usize>, closed: usize, remaining: usize) -> Option<usize> {
    if remaining == 0 {
        return None;
    }

    let active = active?;

    if active > closed {
        return Some(active - 1);
    }

    Some(active.min(remaining - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_editor::DocumentConfig;

    fn editors(count: usize) -> Editors {
        let mut editors = Editors::default();

        for index in 0..count {
            let config = DocumentConfig { path: Some(format!("/w/{index}.rs")), ..DocumentConfig::default() };
            editors.open(Document::new("", config));
        }

        editors
    }

    #[test]
    fn closing_picks_a_sensible_neighbour() {
        let mut all = editors(3);
        all.active = Some(1);
        all.close(1);
        assert_eq!(all.active, Some(1));
        assert_eq!(all.title(1), "2.rs");
        all.close(1);
        assert_eq!(all.active, Some(0));
        all.close(0);
        assert_eq!(all.active, None);
    }

    #[test]
    fn split_shows_one_document_in_two_tabs() {
        let mut all = editors(2);
        all.activate(0);
        assert!(all.split_right());
        assert_eq!((all.active, all.split), (Some(2), Some(Split { other: 0, active_on_right: true })));
        assert!(all.shares_document(0) && all.shares_document(2) && !all.shares_document(1));
        assert_eq!(all.document_tabs(), vec![0, 1]);
        assert_eq!(all.find_path("/w/0.rs"), Some(2));
        assert!(!all.split_right());
        all.focus_other_pane();
        assert_eq!((all.active, all.split), (Some(0), Some(Split { other: 2, active_on_right: false })));
        all.activate(1);
        all.drop_stale_twins();
        assert_eq!((all.tabs.len(), all.active, all.split), (2, Some(0), Some(Split { other: 1, active_on_right: false })));
        all.close(1);
        assert_eq!(all.split, None);
        assert!(all.document(0).is_some());
    }

    #[test]
    fn carets_stay_inside_a_document_shortened_by_its_twin() {
        let mut all = Editors::default();
        all.open(Document::new("hello world", DocumentConfig::default()));
        all.split_right();
        all.tabs[0].view.selections = aide_text::SelectionSet::single(aide_text::Selection::cursor(11));
        let (document, view) = all.pair_mut(1).unwrap();
        view.selections = aide_text::SelectionSet::single(aide_text::Selection::new(5, 11));
        aide_editor::apply_action(document, view, aide_editor::EditorAction::Backspace);
        all.clamp_views();
        assert_eq!(all.tabs[0].view.selections.primary().head, 5);
        all.tabs[0].view.selections = aide_text::SelectionSet::single(aide_text::Selection::cursor(5));
        all.edit_with(1, |document, view| {
            view.selections = aide_text::SelectionSet::single(aide_text::Selection::cursor(0));
            aide_editor::apply_action(document, view, aide_editor::EditorAction::Insert("say ".into()))
        });
        assert_eq!(all.tabs[0].view.selections.primary().head, 9);
        assert_eq!(all.document(0).unwrap().buffer().text(), "say hello");
    }

    #[test]
    fn closing_before_active_shifts_it() {
        let mut all = editors(3);
        all.close(0);
        assert_eq!(all.active, Some(1));
        assert_eq!(all.find_path("/w/2.rs"), Some(1));
    }
}
