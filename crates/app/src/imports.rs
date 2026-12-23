//! Imports written by the language server: the one a completed name
//! needs, added together with the name, and Organize Imports.

use crate::ide::Ide;
use crate::lsp::Completion;
use aide_lsp::{CodeAction, LspPosition, LspRange, Pending, Request, TextEdit};
use aide_text::{Edit, Rope, RopeExt};
use serde_json::Value;

/// What the completion list knows beside its items.
#[derive(Default)]
pub(crate) struct ImportState {
    /// Answers with a list count from this request on: the ones before it
    /// were asked for a list that is closed.
    wanted_from: Option<u64>,
    /// Start of the word whose list the server cut short: every further
    /// letter asks again.
    incomplete_at: Option<usize>,
    /// The request for the import of an item of the open list.
    asked: Option<(u64, usize)>,
    /// A name that was taken before the answer about its import came.
    late: Option<Late>,
    /// The Organize Imports request, and the version of the text then.
    organizing: Option<(u64, u64)>,
}

struct Late {
    request: u64,
    item: Value,
    path: String,
    /// The text the answer is about, and where the name starts in it.
    before: Rope,
    anchor: usize,
    retried: bool,
}

/// `edits` in offsets of `rope`; `None` when one of them touches the line
/// of the name at `anchor` behind its start, where the text has moved on.
fn beside_name(rope: &Rope, anchor: usize, edits: &[TextEdit]) -> Option<Vec<Edit>> {
    let line = rope.offset_to_point(anchor).line;
    let apart = |edit: &TextEdit, start: usize, end: usize| (start <= end && end <= anchor) || edit.range.start.line > line;
    let offsets = |edit: &TextEdit| {
        let (start, end) = (edit.range.start.to_offset(rope), edit.range.end.to_offset(rope));
        apart(edit, start, end).then(|| Edit::new(start, end, edit.text.replace("\r\n", "\n")))
    };
    edits.iter().map(offsets).collect()
}

/// The part of `edit` that changes something, so that carets and folds in
/// what stays the same are left alone.
fn narrowed(edit: &Edit, rope: &Rope) -> Edit {
    let changed = crate::util::smallest_edit(&rope.slice(edit.start..edit.end).to_string(), &edit.text);
    Edit::new(edit.start + changed.start, edit.start + changed.end, changed.text)
}

/// The action among `actions` that puts the imports in order. The server
/// of Rust has none of that name, but one that removes the unused ones.
fn organizer(actions: Vec<CodeAction>) -> Option<CodeAction> {
    let wanted = |action: &CodeAction| action.kind.starts_with("source.organizeImports") || action.title.to_lowercase().ends_with("unused imports");
    actions.into_iter().find(|action| wanted(action) && !action.files.is_empty())
}

impl Ide {
    /// Remembers that the request `id` is for a list the user waits for.
    pub(crate) fn expect_completions(&mut self, id: u64) {
        let from = self.lsp.imports.wanted_from.unwrap_or(id);
        self.lsp.imports.wanted_from = Some(from.min(id));
    }

    /// Whether the answer to `id` is still wanted; older ones are not
    /// from then on.
    pub(crate) fn takes_completions(&mut self, id: u64) -> bool {
        let wanted = self.lsp.imports.wanted_from.is_some_and(|from| id >= from);

        if wanted {
            self.lsp.imports.wanted_from = Some(id + 1);
        }

        wanted
    }

    /// Notes a new list for the word at `anchor`.
    pub(crate) fn completions_shown(&mut self, anchor: usize, incomplete: bool) {
        self.lsp.imports.incomplete_at = incomplete.then_some(anchor);
        self.lsp.imports.asked = None;
        self.ask_for_import();
    }

    /// Whether another letter of the word at `anchor` needs a new list.
    pub(crate) fn needs_longer_list(&self, anchor: usize) -> bool {
        self.lsp.imports.incomplete_at == Some(anchor)
    }

    /// The list was closed: answers on their way are not shown.
    pub(crate) fn close_completion(&mut self) -> Option<Completion> {
        self.lsp.imports.wanted_from = None;
        self.lsp.imports.incomplete_at = None;
        self.lsp.completion.take()
    }

    fn resolve_item(&mut self, index: usize, item: &Value) -> Option<u64> {
        self.lsp_request(index, Request::ResolveCompletion, item.clone(), false).map(|(_, id)| id)
    }

    /// Asks for the import of the selected item ahead of time, so that it
    /// is there when the item is taken.
    pub(crate) fn ask_for_import(&mut self) {
        let Some((completion, index)) = self.lsp.completion.as_ref().zip(self.editors.active) else {
            return;
        };
        let Some(at) = completion.shown.get(completion.selected).copied() else {
            return;
        };

        if self.lsp.imports.asked.is_some_and(|(_, asked)| asked == at) {
            return;
        }

        if let Some(item) = completion.items[at].resolve.clone() {
            self.lsp.imports.asked = self.resolve_item(index, &item).map(|id| (id, at));
        }
    }

    /// The import of the item just taken from `completion`, whose name
    /// starts at `anchor`. One still being asked for is added when the
    /// answer comes.
    pub(crate) fn import_edits(&mut self, index: usize, completion: &Completion, anchor: usize) -> Vec<Edit> {
        let asked = self.lsp.imports.asked.take();
        let Some((at, document)) = completion.shown.get(completion.selected).copied().zip(self.editors.document(index)) else {
            return Vec::new();
        };
        let (item, before, path) = (&completion.items[at], document.rope().clone(), completion.path.clone());

        if let Some(raw) = &item.resolve {
            let request = asked.filter(|(_, asked)| *asked == at).map(|(id, _)| id).or_else(|| self.resolve_item(index, raw));
            self.lsp.imports.late = request.map(|request| Late { request, item: raw.clone(), path, before, anchor, retried: false });
            return Vec::new();
        }

        beside_name(&before, anchor, &item.extra_edits).unwrap_or_default()
    }

    /// The server said what else the item of `pending` changes.
    pub(crate) fn import_resolved(&mut self, pending: &Pending, edits: Vec<TextEdit>) {
        if let Some((_, at)) = self.lsp.imports.asked.filter(|(id, _)| *id == pending.id) {
            if let Some(item) = self.lsp.completion.as_mut().and_then(|completion| completion.items.get_mut(at)) {
                item.extra_edits = edits;
                item.resolve = None;
            }

            return;
        }

        let Some(late) = self.lsp.imports.late.take_if(|late| late.request == pending.id) else {
            return;
        };

        if !edits.is_empty() && !self.add_late_import(&late, &edits) {
            self.import_missed();
        }
    }

    /// Adds an import whose name is in the text already: only while the
    /// text before the name is the one the server saw.
    fn add_late_import(&mut self, late: &Late, edits: &[TextEdit]) -> bool {
        let Some((index, rope)) = self.editors.find_path(&late.path).and_then(|index| Some((index, self.editors.document(index)?.rope()))) else {
            return false;
        };
        let same = rope.len_chars() >= late.anchor && rope.slice(..late.anchor) == late.before.slice(..late.anchor);
        let edits = beside_name(&late.before, late.anchor, edits).filter(|edits| same && edits.iter().all(|edit| edit.end <= late.anchor));
        edits.is_some_and(|edits| self.apply_edits_to_tab(index, edits).is_ok())
    }

    fn import_missed(&mut self) {
        self.set_status("The import was not added; Show Context Actions on the name offers it");
    }

    /// The server gave up on an import, as it does when the text changes
    /// meanwhile. For a name that was taken it is asked once more.
    pub(crate) fn import_failed(&mut self, pending: &Pending) {
        self.lsp.imports.asked = self.lsp.imports.asked.filter(|(id, _)| *id != pending.id);
        let Some(mut late) = self.lsp.imports.late.take_if(|late| late.request == pending.id) else {
            return;
        };
        let again = self.editors.find_path(&late.path).filter(|_| !late.retried).and_then(|index| self.resolve_item(index, &late.item));

        match again {
            Some(request) => {
                (late.request, late.retried) = (request, true);
                self.lsp.imports.late = Some(late);
            }
            None => self.import_missed(),
        }
    }

    /// Asks the language server to sort the imports of the active file and
    /// remove the unused ones.
    pub fn organize_imports(&mut self) {
        let Some((index, document)) = self.editors.active.zip(self.editors.active_document()) else {
            return self.set_status("No file is open");
        };
        let only = if document.language.as_deref() == Some("rust") { "quickfix" } else { "source.organizeImports" };
        let (rope, version) = (document.rope(), document.buffer().version());
        let range = LspRange { start: LspPosition::from_offset(rope, 0), end: LspPosition::from_offset(rope, rope.len_chars()) };
        let params = document.path.as_ref().map(|path| aide_lsp::code_action_of_kind(path, range, only));

        match params.and_then(|params| self.lsp_request(index, Request::OrganizeImports, params, false)) {
            Some((_, id)) => self.lsp.imports.organizing = Some((id, version)),
            None => self.set_status("No language server is ready for this file"),
        }
    }

    /// Applies the answer to [`Ide::organize_imports`].
    pub(crate) fn imports_organized(&mut self, pending: &Pending, actions: Vec<CodeAction>) {
        let asked = self.lsp.imports.organizing.take_if(|(id, _)| *id == pending.id);
        let Some(((_, version), index)) = asked.zip(self.editors.find_path(&pending.path)) else {
            return;
        };
        let Some(document) = self.editors.document(index) else {
            return;
        };

        if document.buffer().version() != version {
            return self.set_status("The file changed meanwhile; organize the imports again");
        }

        let rope = document.rope();
        let files = organizer(actions).map(|action| action.files).unwrap_or_default();
        let edits = files.iter().filter(|file| file.path == pending.path).flat_map(|file| &file.edits);
        let edits = edits.map(|edit| Edit::new(edit.range.start.to_offset(rope), edit.range.end.to_offset(rope), edit.text.replace("\r\n", "\n")));
        let edits: Vec<Edit> = edits.map(|edit| narrowed(&edit, rope)).filter(|edit| edit.start < edit.end || !edit.text.is_empty()).collect();

        if edits.is_empty() {
            return self.set_status("Nothing to change in the imports");
        }

        match self.apply_edits_to_tab(index, edits) {
            Ok(_) => self.set_status("Imports organized"),
            Err(error) => self.set_status(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_editor::EditorAction;
    use aide_lsp::{CompletionItem, FileEdits, LspEvent};
    use aide_workspace::MemoryFs;
    use serde_json::json;

    const PATH: &str = "/w/a.go";

    fn ide(text: &str) -> Ide {
        let mut ide = Ide::new(crate::services::test_services(MemoryFs::new().with_file(PATH, text)));
        ide.open_folder("/w").unwrap();
        ide.open_file(PATH).unwrap();
        ide
    }

    /// Puts the caret at the end of the file.
    fn to_end(ide: &mut Ide) {
        ide.run_command("editor.document_end", Value::Null).unwrap();
    }

    fn insert(line: usize, text: &str) -> TextEdit {
        let at = LspPosition { line, character: 0 };
        TextEdit { range: LspRange { start: at, end: at }, text: text.into() }
    }

    fn item(name: &str) -> CompletionItem {
        CompletionItem {
            label: name.into(),
            detail: String::new(),
            kind: "struct",
            insert_text: name.into(),
            edit: None,
            sort_text: name.into(),
            filter_text: name.into(),
            extra_edits: Vec::new(),
            resolve: None,
        }
    }

    fn pending(id: u64, request: Request) -> Pending {
        Pending { id, request, path: PATH.into(), version: 1 }
    }

    fn list(ide: &mut Ide, id: u64, items: Vec<CompletionItem>) {
        ide.assist_event(LspEvent::Completions { pending: pending(id, Request::Completion), items, incomplete: true });
    }

    fn text(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().rope().to_string()
    }

    #[test]
    fn taking_a_name_adds_its_import_as_one_step() {
        let mut ide = ide("package a\n\nvar x = Buff");
        to_end(&mut ide);
        ide.expect_completions(1);
        list(&mut ide, 1, vec![CompletionItem { extra_edits: vec![insert(1, "import \"bytes\"\n")], ..item("Buffer") }]);
        ide.accept_completion();
        assert_eq!(text(&ide), "package a\nimport \"bytes\"\n\nvar x = Buffer");
        ide.edit(EditorAction::Insert("!".into()));
        assert!(text(&ide).ends_with("Buffer!"), "the caret stays behind the name");
        ide.run_command("editor.undo", Value::Null).unwrap();
        ide.run_command("editor.undo", Value::Null).unwrap();
        assert_eq!(text(&ide), "package a\n\nvar x = Buff");
    }

    fn taken_early(before: &str) -> Ide {
        let mut ide = ide(before);
        to_end(&mut ide);
        let rope = ide.editors.active_document().unwrap().rope().clone();
        let late = Late { request: 5, item: json!({}), path: PATH.into(), anchor: rope.len_chars(), before: rope, retried: true };
        ide.edit(EditorAction::Insert("Buffer{}\n".into()));
        ide.lsp.imports.late = Some(late);
        ide
    }

    #[test]
    fn an_import_that_comes_late_is_still_added() {
        let answer = |ide: &mut Ide| ide.import_resolved(&pending(5, Request::ResolveCompletion), vec![insert(0, "import b\n")]);
        let mut ide = taken_early("package a\nvar x = ");
        answer(&mut ide);
        assert_eq!(text(&ide), "import b\npackage a\nvar x = Buffer{}\n");
        answer(&mut ide);
        assert_eq!(text(&ide).matches("import").count(), 1, "an answer counts once");

        let mut ide = taken_early("package a\nvar x = ");
        ide.run_command("editor.document_start", Value::Null).unwrap();
        ide.edit(EditorAction::Insert("// ".into()));
        answer(&mut ide);
        assert!(!text(&ide).contains("import") && ide.status.contains("not added"), "not into text the server has not seen");
        let mut ide = taken_early("package a\n");
        ide.import_failed(&pending(5, Request::ResolveCompletion));
        assert!(ide.status.contains("not added"));
    }

    #[test]
    fn an_answer_for_a_closed_list_does_not_open_it_again() {
        let mut ide = ide("Buf");
        to_end(&mut ide);
        ide.expect_completions(1);
        ide.expect_completions(2);
        list(&mut ide, 1, vec![item("Buffer"), item("Buffers")]);
        assert!(ide.lsp.completion.is_some() && ide.needs_longer_list(0));
        ide.lsp.completion.as_mut().unwrap().selected = 1;
        list(&mut ide, 2, vec![item("BufA"), item("Buffer"), item("Buffers")]);
        assert_eq!(ide.lsp.completion.as_ref().unwrap().chosen().unwrap().label, "Buffers", "the row stays");
        ide.expect_completions(3);
        ide.accept_completion();
        list(&mut ide, 3, vec![item("Buffers")]);
        assert!(ide.lsp.completion.is_none() && !ide.needs_longer_list(0));
    }

    #[test]
    fn organizing_changes_only_what_differs() {
        let mut ide = ide("use b;\nuse a;\n\nfn main() {}\n");
        let whole = LspRange { start: LspPosition::default(), end: LspPosition { line: 4, character: 0 } };
        let files = vec![FileEdits { path: PATH.into(), edits: vec![TextEdit { range: whole, text: "use a;\n\nfn main() {}\n".into() }] }];
        let action = CodeAction { title: "Remove all unused imports".into(), kind: "quickfix".into(), files, command: None };
        to_end(&mut ide);
        ide.edit(EditorAction::Insert("// end".into()));
        ide.run_command("editor.undo", Value::Null).unwrap();
        let version = ide.editors.active_document().unwrap().buffer().version();
        ide.lsp.imports.organizing = Some((7, version));
        ide.imports_organized(&pending(7, Request::OrganizeImports), vec![action.clone()]);
        assert_eq!((text(&ide).as_str(), ide.status.as_str()), ("use a;\n\nfn main() {}\n", "Imports organized"));
        ide.edit(EditorAction::Insert("x".into()));
        assert!(text(&ide).ends_with("}\nx"), "the caret stays at the end: {}", text(&ide));
        ide.lsp.imports.organizing = Some((8, version));
        ide.imports_organized(&pending(8, Request::OrganizeImports), vec![action]);
        assert!(ide.status.contains("changed meanwhile"));
    }
}
