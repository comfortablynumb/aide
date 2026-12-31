//! Language server features beyond navigation: quick fixes (code actions),
//! parameter info (signature help) and project-wide symbol search.

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use aide_lsp::{CodeAction, Diagnostic, FileEdits, LspPosition, LspRange, Request, SignatureInfo, SymbolInfo};
use serde_json::Value;

const SYMBOL_LIMIT: usize = 60;

/// The signature shown while the arguments of a call are typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureTip {
    pub info: SignatureInfo,
    /// Offset of the caret when it was requested; the tip is drawn there.
    pub offset: usize,
}

/// The diagnostics a server matches its fixes against: those on the lines
/// of `range`.
pub(crate) fn diagnostics_in(all: &[Diagnostic], range: LspRange) -> Vec<Diagnostic> {
    all.iter().filter(|item| item.range.start.line <= range.end.line && item.range.end.line >= range.start.line).cloned().collect()
}

impl Ide {
    /// Parameters of a code action request for the selection of tab `index`.
    pub(crate) fn code_action_params(&self, index: usize, range: Option<LspRange>) -> Option<Value> {
        let document = self.editors.document(index)?;
        let selection = self.editors.tabs.get(index)?.view.selections.primary();
        let rope = document.rope();
        let own = LspRange { start: LspPosition::from_offset(rope, selection.start()), end: LspPosition::from_offset(rope, selection.end()) };
        let range = range.unwrap_or(own);
        let path = document.path.as_ref()?;
        let known = self.lsp.raw_diagnostics.get(path).map(Vec::as_slice).unwrap_or_default();
        Some(aide_lsp::code_action(path, range, &diagnostics_in(known, range)))
    }

    /// Asks for the quick fixes at the caret (Alt+Enter).
    pub fn request_code_actions(&mut self) {
        let params = self.editors.active.and_then(|index| Some((index, self.code_action_params(index, None)?)));
        let sent = params.and_then(|(index, params)| self.lsp_request(index, Request::CodeAction, params, false));

        if sent.is_none() && self.has_own_fixes() {
            self.lsp.actions.clear();
            crate::commands::open_popup(self, PopupMode::QuickFix);
        } else if sent.is_none() {
            self.set_status("No language server is ready for this file");
        }
    }

    /// Whether something is offered here besides the language server's.
    fn has_own_fixes(&self) -> bool {
        !self.c_fixes().is_empty() || self.agent_fixes().is_some()
    }

    /// Remembers the offered actions; they are applied by index.
    pub(crate) fn store_code_actions(&mut self, path: &str, actions: Vec<CodeAction>) {
        self.lsp.actions = actions;
        self.lsp.actions_path = Some(path.to_string());
    }

    pub(crate) fn show_code_actions(&mut self, path: &str, actions: Vec<CodeAction>) {
        if actions.is_empty() && !self.has_own_fixes() {
            return self.set_status("No quick fixes here");
        }

        self.store_code_actions(path, actions);
        crate::commands::open_popup(self, PopupMode::QuickFix);
    }

    pub(crate) fn quick_fix_items(&self, query: &str) -> Vec<PopupItem> {
        let matches = |action: &&CodeAction| query.is_empty() || aide_workspace::fuzzy_score(query, &action.title).is_some();
        let item = |(index, action): (usize, &CodeAction)| PopupItem {
            label: action.title.clone(),
            detail: action.kind.clone(),
            action: PopupAction::QuickFix(index),
        };
        let wanted = |own: &PopupItem| query.is_empty() || aide_workspace::fuzzy_score(query, &own.label).is_some();
        let own = self.c_fixes().into_iter().filter(wanted);
        let served = self.lsp.actions.iter().enumerate().filter(|(_, action)| matches(action)).map(item);
        own.chain(served).chain(self.agent_fixes().filter(wanted)).collect()
    }

    /// Applies one of the offered actions: its edits, then its command.
    pub fn apply_code_action(&mut self, index: usize) -> Result<String, String> {
        let action = self.lsp.actions.get(index).cloned().ok_or("no such quick fix; ask for the code actions again")?;
        let edits = self.apply_edit_set(&action.files)?;
        let tab = self.lsp.actions_path.clone().and_then(|path| self.editors.find_path(&path));

        if let Some((command, tab)) = action.command.as_ref().zip(tab) {
            self.lsp_request(tab, Request::ExecuteCommand, aide_lsp::execute_command(command), false).ok_or("the language server is not running")?;
        }

        self.lsp.actions.clear();
        self.set_status(format!("{}: {edits} edits", action.title));
        Ok(action.title)
    }

    /// Applies edits to several files (buffers only) and counts them.
    pub(crate) fn apply_edit_set(&mut self, files: &[FileEdits]) -> Result<usize, String> {
        let mut edits = 0;

        for file in files {
            edits += self.apply_file_edits(file).map_err(|error| error.to_string())?;
        }

        Ok(edits)
    }

    /// Asks for the signature of the call around the caret.
    pub fn request_signature(&mut self) {
        let Some(index) = self.editors.active else {
            return;
        };
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return;
        };
        let position = LspPosition::from_offset(document.rope(), view.selections.primary().head);
        let params = document.path.as_ref().map(|path| aide_lsp::text_document_position(path, position));

        if let Some(params) = params {
            self.lsp_request(index, Request::SignatureHelp, params, false);
        }
    }

    pub(crate) fn show_signature(&mut self, info: Option<SignatureInfo>) {
        let offset = self.editors.active_view().map(|view| view.selections.primary().head);
        self.lsp.signature = info.zip(offset).map(|(info, offset)| SignatureTip { info, offset });
    }

    /// Typing `(` or `,` asks for parameter info; while it is shown every
    /// edit refreshes it, and `)` closes it.
    pub(crate) fn signature_after_edit(&mut self, typed: Option<&str>) {
        match typed {
            Some(")") => self.lsp.signature = None,
            Some("(" | ",") => self.request_signature(),
            _ if self.lsp.signature.is_some() => self.request_signature(),
            _ => {}
        }
    }

    /// Asks a running language server for project symbols matching `query`;
    /// the answer fills the open search popup.
    pub fn request_workspace_symbols(&mut self, query: &str) -> bool {
        self.lsp.workspace_symbols.clear();
        let ready =
            |index: &usize| self.editors.document(*index).and_then(|document| document.language.as_deref()).is_some_and(|language| self.lsp.is_ready(language));
        let tab = self.editors.active.filter(ready).or_else(|| (0..self.editors.tabs.len()).find(ready));
        let sent = tab.filter(|_| !query.is_empty()).and_then(|tab| self.lsp_request(tab, Request::WorkspaceSymbols, aide_lsp::workspace_symbol(query), false));
        sent.is_some()
    }

    pub(crate) fn show_workspace_symbols(&mut self, symbols: Vec<SymbolInfo>) {
        self.lsp.workspace_symbols = symbols;
        crate::commands::refill_popup(self);
    }

    /// Symbols of the project first, then of libraries; best name match
    /// first within each group.
    pub(crate) fn workspace_symbol_items(&self, query: &str) -> Vec<PopupItem> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let rank = |symbol: &&SymbolInfo| {
            let score = aide_workspace::fuzzy_score(query, &symbol.name).map_or(0, |found| found.score);
            (!symbol.location.path.starts_with(root), -score, symbol.name.len())
        };
        let mut symbols: Vec<&SymbolInfo> = self.lsp.workspace_symbols.iter().collect();
        symbols.sort_by_key(rank);
        let item = |symbol: &SymbolInfo| PopupItem {
            label: symbol.name.clone(),
            detail: format!("{}  {}", symbol.kind, aide_workspace::relative_to(&symbol.location.path, root)),
            action: PopupAction::Jump(self.location_of(&symbol.location)),
        };
        symbols.into_iter().take(SYMBOL_LIMIT).map(item).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_lsp::{DiagnosticSeverity, TextEdit};
    use aide_workspace::MemoryFs;

    fn range(start: usize, end: usize) -> LspRange {
        LspRange { start: LspPosition { line: start, character: 0 }, end: LspPosition { line: end, character: 4 } }
    }

    fn diagnostic(line: usize) -> Diagnostic {
        Diagnostic { range: range(line, line), severity: DiagnosticSeverity::Error, message: format!("problem {line}"), source: "clang".into() }
    }

    #[test]
    fn only_diagnostics_on_the_asked_lines_are_sent() {
        let all = [diagnostic(1), diagnostic(4), diagnostic(9)];
        let lines: Vec<usize> = diagnostics_in(&all, range(3, 5)).iter().map(|item| item.range.start.line).collect();
        assert_eq!(lines, vec![4]);
    }

    #[test]
    fn a_chosen_quick_fix_edits_the_buffer() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "int x\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.c").unwrap();
        let edit = TextEdit { range: LspRange { start: LspPosition { line: 0, character: 5 }, end: LspPosition { line: 0, character: 5 } }, text: ";".into() };
        let action = CodeAction {
            title: "Insert ';'".into(),
            kind: "quickfix".into(),
            files: vec![FileEdits { path: "/w/a.c".into(), edits: vec![edit] }],
            command: None,
        };
        ide.show_code_actions("/w/a.c", vec![action]);
        assert_eq!(ide.popup.as_ref().unwrap().items[0].label, "Insert ';'");
        assert_eq!(ide.quick_fix_items("zzz").len(), 0);
        assert_eq!(ide.apply_code_action(0).unwrap(), "Insert ';'");
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "int x;\n");
        assert!(ide.apply_code_action(0).is_err());
        ide.show_code_actions("/w/a.c", Vec::new());
        assert_eq!(ide.status, "No quick fixes here");
    }

    #[test]
    fn parameter_info_follows_typing() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "f(1, 2)\n")));
        ide.open_file("/w/a.c").unwrap();
        ide.show_signature(Some(SignatureInfo { label: "f(int a, int b)".into(), active: Some((2, 7)) }));
        assert_eq!(ide.lsp.signature.as_ref().unwrap().offset, 0);
        ide.signature_after_edit(Some(")"));
        assert_eq!(ide.lsp.signature, None);
    }
}
