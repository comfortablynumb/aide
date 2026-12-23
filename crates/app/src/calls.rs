//! The call hierarchy: who calls a function, or what it calls, as a tree
//! in the Usages tool window. Each level is asked for when it is opened.

use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use aide_lsp::{call_item, CallItem, LspLocation, Pending, Request};
use aide_workspace::relative_to;

/// Calls listed below one function.
const MAX_CHILDREN: usize = 500;
/// Characters a level is indented by.
pub(crate) const INDENT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Branch {
    Closed,
    /// Its calls were asked for.
    Waiting,
    Open,
    /// It has none.
    Empty,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallRow {
    /// Unique in the tree; rows move when others open.
    id: u64,
    pub item: CallItem,
    pub depth: usize,
    pub branch: Branch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallTree {
    /// Whether it goes from a function to its callers.
    pub incoming: bool,
    language: String,
    pub rows: Vec<CallRow>,
    next: u64,
    /// The rows whose calls are on their way, by request.
    asked: Vec<(u64, u64)>,
}

impl CallTree {
    fn new(incoming: bool, language: &str, roots: Vec<CallItem>) -> Self {
        let mut tree = Self { incoming, language: language.to_string(), rows: Vec::new(), next: 0, asked: Vec::new() };
        tree.insert(0, 0, roots);
        tree
    }

    fn insert(&mut self, at: usize, depth: usize, items: Vec<CallItem>) {
        let first = self.next;
        self.next += items.len() as u64;
        let rows = items.into_iter().zip(first..).map(|(item, id)| CallRow { id, item, depth, branch: Branch::Closed });
        self.rows.splice(at..at, rows);
    }

    /// Puts the calls of the row that request `id` was for below it.
    fn answer(&mut self, request: u64, mut items: Vec<CallItem>) {
        let Some(at) = self.asked.iter().position(|(asked, _)| *asked == request) else {
            return;
        };
        let (_, row) = self.asked.swap_remove(at);
        let Some(at) = self.rows.iter().position(|other| other.id == row && other.branch == Branch::Waiting) else {
            return;
        };
        items.truncate(MAX_CHILDREN);
        self.rows[at].branch = if items.is_empty() { Branch::Empty } else { Branch::Open };
        self.insert(at + 1, self.rows[at].depth + 1, items);
    }

    /// Takes away what is below a row.
    fn close(&mut self, at: usize) {
        let depth = self.rows[at].depth;
        let end = self.rows[at + 1..].iter().position(|row| row.depth <= depth).map_or(self.rows.len(), |below| at + 1 + below);
        self.rows.drain(at + 1..end);
        self.rows[at].branch = Branch::Closed;
    }
}

impl Ide {
    pub fn show_callers(&mut self) {
        self.lsp.calls_incoming = true;
        self.request_at_caret(Request::PrepareCalls, aide_lsp::text_document_position);
    }

    pub fn show_callees(&mut self) {
        self.lsp.calls_incoming = false;
        self.request_at_caret(Request::PrepareCalls, aide_lsp::text_document_position);
    }

    /// Takes an answer about calls: the function at the caret, which
    /// starts a tree, or the calls of a row of it.
    pub(crate) fn calls_event(&mut self, language: &str, pending: &Pending, items: Vec<CallItem>) {
        if pending.request != Request::PrepareCalls {
            if let Some(tree) = self.lsp.calls.as_mut().filter(|tree| tree.language == language) {
                tree.answer(pending.id, items);
            }

            return self.request_redraw();
        }

        if items.is_empty() {
            return self.set_status("There is no function at the caret");
        }

        let incoming = self.lsp.calls_incoming;
        self.set_status(if incoming { "Callers; Right opens a level" } else { "Calls made; Right opens a level" });
        self.lsp.calls = Some(CallTree::new(incoming, language, items));
        self.panels.remove("usages");
        self.show_panel("usages");
        self.open_call_row(0);
    }

    /// Asks for what is below a row of the tree.
    pub(crate) fn open_call_row(&mut self, at: usize) {
        let Some((tree, row)) = self.lsp.calls.as_ref().and_then(|tree| tree.rows.get(at).map(|row| (tree, row))) else {
            return;
        };

        if row.branch != Branch::Closed {
            return;
        }

        let (request, params) = (if tree.incoming { Request::IncomingCalls } else { Request::OutgoingCalls }, call_item(&row.item));
        let language = tree.language.clone();
        let mut speaks = (0..self.editors.tabs.len()).filter(|index| self.editors.document(*index).is_some_and(|doc| doc.language.as_ref() == Some(&language)));
        let sent = speaks.next().and_then(|index| self.lsp_request(index, request, params, false));

        match (sent, self.lsp.calls.as_mut()) {
            (Some((_, id)), Some(tree)) => {
                tree.rows[at].branch = Branch::Waiting;
                tree.asked.push((id, tree.rows[at].id));
            }
            _ => self.set_status("No language server is ready to tell; open a file of the project"),
        }
    }

    pub(crate) fn toggle_call_row(&mut self, at: usize) {
        match self.lsp.calls.as_mut().and_then(|tree| tree.rows.get(at).map(|row| row.branch)) {
            Some(Branch::Open) => self.lsp.calls.iter_mut().for_each(|tree| tree.close(at)),
            _ => self.open_call_row(at),
        }

        self.request_redraw();
    }

    /// Left and Right on a row of the tree; false when none is shown.
    pub(crate) fn step_call_row(&mut self, open: bool) -> bool {
        let selected = self.panels.get("usages").and_then(|state| state.selected).unwrap_or(0);
        let Some(branch) = self.lsp.calls.as_ref().and_then(|tree| tree.rows.get(selected)).map(|row| row.branch) else {
            return false;
        };

        if open != (branch == Branch::Open) {
            self.toggle_call_row(selected);
        }

        true
    }

    /// The request for calls of a row failed.
    pub(crate) fn calls_failed(&mut self, id: u64, message: String) {
        if let Some(tree) = self.lsp.calls.as_mut() {
            tree.answer(id, Vec::new());
        }

        self.set_status(message);
    }

    pub(crate) fn call_line(&self, row: &CallRow) -> PanelLine {
        let location = self.location_of(&LspLocation { path: row.item.path.clone(), range: row.item.range });
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let note = if row.branch == Branch::Waiting { "  \u{2026}" } else { "" };
        let text = format!("{}{}  {}:{}{note}", " ".repeat((row.depth + 1) * INDENT), row.item.name, relative_to(&location.path, root), location.line);
        PanelLine { text, tone: Tone::Normal, location: Some(location) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn item(name: &str) -> CallItem {
        CallItem {
            name: name.into(),
            kind: "function",
            detail: String::new(),
            path: "/w/a.rs".into(),
            range: Default::default(),
            raw: serde_json::json!({ "name": name }),
        }
    }

    fn shown(tree: &CallTree) -> Vec<String> {
        tree.rows.iter().map(|row| format!("{}{}", " ".repeat(row.depth), row.item.name)).collect()
    }

    #[test]
    fn levels_open_below_their_row_and_close_again() {
        let mut tree = CallTree::new(true, "rust", vec![item("a")]);
        tree.rows[0].branch = Branch::Waiting;
        tree.asked.push((7, 0));
        tree.answer(9, vec![item("other")]);
        assert_eq!(shown(&tree), ["a"], "not what was asked for");
        tree.answer(7, vec![item("b"), item("c")]);
        tree.rows[1].branch = Branch::Waiting;
        tree.asked.push((8, tree.rows[1].id));
        tree.answer(8, vec![item("a")]);
        assert_eq!(shown(&tree), ["a", " b", "  a", " c"], "a function can come again");
        tree.close(1);
        assert_eq!(shown(&tree), ["a", " b", " c"]);
        tree.close(0);
        assert_eq!((shown(&tree), tree.rows[0].branch), (vec!["a".to_string()], Branch::Closed));
        tree.rows[0].branch = Branch::Waiting;
        tree.asked.push((9, 0));
        tree.answer(9, Vec::new());
        assert_eq!(tree.rows[0].branch, Branch::Empty);
    }

    #[test]
    fn the_tree_takes_the_place_of_the_usages() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "fn a() {}\n")));
        ide.open_folder("/w").unwrap();
        ide.show_callers();
        assert!(ide.status.contains("No language server"));
        let pending = Pending { id: 1, request: Request::PrepareCalls, path: "/w/a.rs".into(), version: 1 };
        ide.calls_event("rust", &pending, vec![item("a")]);
        assert_eq!((ide.panel_len("usages"), ide.panel_lines("usages", 0, 9)[0].text.as_str()), (1, "   a  a.rs:1"));
        assert!(ide.step_call_row(true) && ide.status.contains("open a file"));
        ide.list_usages(Vec::new());
        assert!(ide.lsp.calls.is_none() && !ide.step_call_row(true));
    }
}
