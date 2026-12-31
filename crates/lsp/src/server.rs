use crate::types::{
    CallItem, CodeAction, CompletionItem, Diagnostic, FileEdits, InlayHint, LspLocation, LspRange, SemanticToken, SignatureInfo, SymbolInfo, TextEdit,
};
use crate::{params, parse};
use aide_text::Change;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Where the client's messages go (the server's standard input).
pub trait Outbox {
    fn send(&self, message: Value);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Completion,
    /// What else taking a completion changes: its import.
    ResolveCompletion,
    Hover,
    Definition,
    References,
    Symbols,
    Formatting,
    Rename,
    CodeAction,
    OrganizeImports,
    SignatureHelp,
    WorkspaceSymbols,
    ExecuteCommand,
    InlayHints,
    SemanticTokens,
    Implementation,
    TypeDefinition,
    /// The other places of a symbol in the same file.
    Highlights,
    /// The function a call hierarchy starts from, who calls it, and what
    /// it calls.
    PrepareCalls,
    IncomingCalls,
    OutgoingCalls,
    /// The type a type hierarchy starts from, what it builds on, and what
    /// builds on it.
    PrepareTypes,
    Supertypes,
    Subtypes,
    /// The implementations, in place of a type hierarchy.
    Implemented,
    /// What else changes when a file gets another name.
    RenameFiles,
}

impl Request {
    /// Whether the answer is a change of text: one that was made for an
    /// older text would garble the file.
    fn changes_text(self) -> bool {
        matches!(self, Request::Formatting | Request::Rename | Request::RenameFiles | Request::CodeAction | Request::OrganizeImports | Request::ExecuteCommand)
    }

    fn method(self) -> &'static str {
        match self {
            Request::Completion => "textDocument/completion",
            Request::ResolveCompletion => "completionItem/resolve",
            Request::Hover => "textDocument/hover",
            Request::Definition => "textDocument/definition",
            Request::References => "textDocument/references",
            Request::Symbols => "textDocument/documentSymbol",
            Request::Formatting => "textDocument/formatting",
            Request::Rename => "textDocument/rename",
            Request::RenameFiles => "workspace/willRenameFiles",
            Request::CodeAction | Request::OrganizeImports => "textDocument/codeAction",
            Request::SignatureHelp => "textDocument/signatureHelp",
            Request::WorkspaceSymbols => "workspace/symbol",
            Request::ExecuteCommand => "workspace/executeCommand",
            Request::InlayHints => "textDocument/inlayHint",
            Request::SemanticTokens => "textDocument/semanticTokens/full",
            Request::Implementation | Request::Implemented => "textDocument/implementation",
            Request::TypeDefinition => "textDocument/typeDefinition",
            Request::Highlights => "textDocument/documentHighlight",
            Request::PrepareCalls => "textDocument/prepareCallHierarchy",
            Request::IncomingCalls => "callHierarchy/incomingCalls",
            Request::OutgoingCalls => "callHierarchy/outgoingCalls",
            Request::PrepareTypes => "textDocument/prepareTypeHierarchy",
            Request::Supertypes => "typeHierarchy/supertypes",
            Request::Subtypes => "typeHierarchy/subtypes",
        }
    }
}

/// A request in flight, returned with its answer so stale answers (the
/// document changed meanwhile) can be recognised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// Request id, unique within one server session.
    pub id: u64,
    pub request: Request,
    pub path: String,
    /// Document version when the request was made.
    pub version: u64,
}

/// JSON-RPC error code of a method the server does not implement.
const METHOD_NOT_FOUND: i64 = -32601;

#[derive(Debug, Clone, PartialEq)]
pub enum LspEvent {
    /// The server finished background work such as indexing; answers that
    /// depend on the whole project are worth asking for again.
    WorkDone,
    Tokens {
        pending: Pending,
        tokens: Vec<SemanticToken>,
    },
    Ready,
    Diagnostics {
        path: String,
        items: Vec<Diagnostic>,
    },
    Completions {
        pending: Pending,
        items: Vec<CompletionItem>,
        /// The server left some out that a longer word would show.
        incomplete: bool,
    },
    /// The further edits of one completion.
    Resolved {
        pending: Pending,
        edits: Vec<TextEdit>,
    },
    Hover {
        pending: Pending,
        text: Option<String>,
    },
    Locations {
        pending: Pending,
        locations: Vec<LspLocation>,
    },
    Highlights {
        pending: Pending,
        ranges: Vec<LspRange>,
    },
    Calls {
        pending: Pending,
        items: Vec<CallItem>,
    },
    Symbols {
        pending: Pending,
        symbols: Vec<SymbolInfo>,
    },
    Edits {
        pending: Pending,
        files: Vec<FileEdits>,
    },
    Actions {
        pending: Pending,
        actions: Vec<CodeAction>,
    },
    Hints {
        pending: Pending,
        hints: Vec<InlayHint>,
    },
    Signature {
        pending: Pending,
        info: Option<SignatureInfo>,
    },
    /// A server command finished; its effect arrives as `ApplyEdit`.
    Done {
        pending: Pending,
    },
    /// The server asks the client to change files (after a command).
    ApplyEdit {
        files: Vec<FileEdits>,
    },
    Failed {
        pending: Pending,
        message: String,
        /// The server does not have the method at all, as opposed to
        /// being busy or having no answer for now.
        unsupported: bool,
    },
    /// The server's view of the code changed (it finished loading the
    /// project): inlay hints and semantic tokens should be asked again.
    Refresh,
    Message(String),
}

/// One language server session.
pub struct LanguageServer {
    outbox: Box<dyn Outbox>,
    next_id: u64,
    initialize_id: u64,
    ready: bool,
    incremental: bool,
    /// Messages held back until the server is initialized.
    queued: Vec<Value>,
    pending: BTreeMap<u64, Pending>,
    open: BTreeMap<String, u64>,
    /// The server loads the project. rust-analyzer goes on answering
    /// meanwhile, for the text from before the last edits.
    loading: bool,
    /// Files with edits that it has not looked at.
    behind: BTreeSet<String>,
    trigger_characters: Vec<String>,
    /// Token type names of the server's semantic token legend.
    token_legend: Vec<String>,
}

impl LanguageServer {
    /// Starts the handshake by sending `initialize`.
    pub fn new(outbox: Box<dyn Outbox>, root: Option<&str>, process_id: u32) -> Self {
        Self::with_options(outbox, root, process_id, Value::Null)
    }

    /// The same, with options only this server knows.
    pub fn with_options(outbox: Box<dyn Outbox>, root: Option<&str>, process_id: u32, options: Value) -> Self {
        let server = Self {
            outbox,
            next_id: 2,
            initialize_id: 1,
            ready: false,
            incremental: false,
            queued: Vec::new(),
            pending: BTreeMap::new(),
            open: BTreeMap::new(),
            loading: true,
            behind: BTreeSet::new(),
            trigger_characters: Vec::new(),
            token_legend: Vec::new(),
        };
        let mut params = params::initialize(root, process_id);

        if !options.is_null() {
            params["initializationOptions"] = options;
        }

        server.outbox.send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params }));
        server
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn is_open(&self, path: &str) -> bool {
        self.open.contains_key(path)
    }

    /// Characters after which the server wants to be asked for completions.
    pub fn trigger_characters(&self) -> &[String] {
        &self.trigger_characters
    }

    fn post(&mut self, message: Value) {
        if self.ready {
            self.outbox.send(message);
        } else {
            self.queued.push(message);
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.post(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub fn did_open(&mut self, path: &str, language_id: &str, text: &str) {
        if self.open.insert(path.to_string(), 1).is_none() {
            self.notify("textDocument/didOpen", params::did_open(path, language_id, text));
        }
    }

    /// Reports edits. `full_text` is only called when the server cannot
    /// take incremental changes.
    pub fn did_change(&mut self, path: &str, changes: &[Change], full_text: impl FnOnce() -> String) {
        let Some(version) = self.open.get_mut(path) else {
            return;
        };
        *version += 1;
        let version = *version;

        if self.loading {
            self.behind.insert(path.to_string());
        }

        let params = match self.incremental && self.ready {
            true => params::did_change_incremental(path, version, changes),
            false => params::did_change_full(path, version, &full_text()),
        };
        self.notify("textDocument/didChange", params);
    }

    /// Whether the answer to a request about `path` would change text that
    /// the server does not know yet. Other files count for all but
    /// formatting.
    pub fn is_behind(&self, request: Request, path: &str) -> bool {
        request.changes_text() && if request == Request::Formatting { self.behind.contains(path) } else { !self.behind.is_empty() }
    }

    /// Whether the text of a file is still what the request was made for.
    pub fn is_current(&self, pending: &Pending) -> bool {
        self.open.get(&pending.path).is_none_or(|version| *version == pending.version)
    }

    fn set_loading(&mut self, loading: bool) {
        self.loading = loading;

        if !loading {
            self.behind.clear();
        }
    }

    pub fn did_save(&mut self, path: &str) {
        if self.is_open(path) {
            self.notify("textDocument/didSave", json!({ "textDocument": params::text_document(path) }));
        }
    }

    pub fn did_close(&mut self, path: &str) {
        if self.open.remove(path).is_some() {
            self.notify("textDocument/didClose", json!({ "textDocument": params::text_document(path) }));
        }
    }

    /// Sends a request about `path`; its answer arrives as an event.
    pub fn request(&mut self, request: Request, path: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let version = self.open.get(path).copied().unwrap_or(0);
        self.pending.insert(id, Pending { id, request, path: path.to_string(), version });
        self.post(json!({ "jsonrpc": "2.0", "id": id, "method": request.method(), "params": params }));
        id
    }

    /// Current sync version of an open document.
    pub fn version(&self, path: &str) -> u64 {
        self.open.get(path).copied().unwrap_or(0)
    }

    /// Processes one message from the server.
    pub fn handle(&mut self, message: &Value) -> Vec<LspEvent> {
        let id = message.get("id").filter(|id| !id.is_null());

        match (message.get("method").and_then(Value::as_str), id) {
            (Some(method), Some(id)) => self.answer_server_request(method, id, message.get("params")),
            (Some(method), None) => self.notification(method, message.get("params").unwrap_or(&Value::Null)),
            (None, Some(id)) => self.response(id.as_u64().unwrap_or(0), message),
            (None, None) => Vec::new(),
        }
    }

    /// Requests from the server get the minimal valid answer; a request to
    /// apply an edit is passed on.
    fn answer_server_request(&mut self, method: &str, id: &Value, params: Option<&Value>) -> Vec<LspEvent> {
        let edit = params.and_then(|params| params.get("edit")).filter(|_| method == "workspace/applyEdit");
        let result = match method {
            "workspace/applyEdit" => json!({ "applied": true }),
            "workspace/configuration" => {
                let count = params.and_then(|params| params.get("items")).and_then(Value::as_array).map_or(0, Vec::len);
                Value::Array(vec![Value::Null; count])
            }
            _ => Value::Null,
        };
        self.outbox.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        let refresh = matches!(method, "workspace/inlayHint/refresh" | "workspace/semanticTokens/refresh").then_some(LspEvent::Refresh);
        edit.map(|edit| LspEvent::ApplyEdit { files: parse::workspace_edit(edit) }).into_iter().chain(refresh).collect()
    }

    fn notification(&mut self, method: &str, params: &Value) -> Vec<LspEvent> {
        match method {
            "$/progress" if params.get("value").and_then(|value| value.get("kind")).and_then(Value::as_str) == Some("end") => vec![LspEvent::WorkDone],
            "experimental/serverStatus" => {
                self.set_loading(params.get("quiescent").and_then(Value::as_bool) == Some(false));
                Vec::new()
            }
            "textDocument/publishDiagnostics" => parse::diagnostics(params).map(|(path, items)| LspEvent::Diagnostics { path, items }).into_iter().collect(),
            "window/showMessage" | "window/logMessage" => {
                let text = params.get("message").and_then(Value::as_str).unwrap_or_default().to_string();
                vec![LspEvent::Message(text)]
            }
            _ => Vec::new(),
        }
    }

    fn response(&mut self, id: u64, message: &Value) -> Vec<LspEvent> {
        if id == self.initialize_id && !self.ready {
            return self.initialized(message.get("result").unwrap_or(&Value::Null));
        }

        let Some(pending) = self.pending.remove(&id) else {
            return Vec::new();
        };

        if let Some(error) = message.get("error") {
            let text = error.get("message").and_then(Value::as_str).unwrap_or("request failed").to_string();
            let unsupported = error.get("code").and_then(Value::as_i64) == Some(METHOD_NOT_FOUND);
            return vec![LspEvent::Failed { pending, message: text, unsupported }];
        }

        let result = message.get("result").unwrap_or(&Value::Null);

        if pending.request == Request::SemanticTokens {
            return vec![LspEvent::Tokens { tokens: parse::semantic_tokens(result, &self.token_legend), pending }];
        }

        vec![answer(pending, result)]
    }

    fn initialized(&mut self, result: &Value) -> Vec<LspEvent> {
        let capabilities = result.get("capabilities").unwrap_or(&Value::Null);
        let sync = capabilities.get("textDocumentSync");
        let kind = sync.and_then(|sync| sync.get("change").or(Some(sync))).and_then(Value::as_u64);
        self.incremental = kind == Some(2);
        let triggers = capabilities.get("completionProvider").and_then(|provider| provider.get("triggerCharacters")).and_then(Value::as_array);
        self.trigger_characters = triggers.into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        let legend = capabilities.get("semanticTokensProvider").and_then(|provider| provider.get("legend")?.get("tokenTypes")?.as_array());
        self.token_legend = legend.into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        // The one server that tells when it is done.
        let name = result.get("serverInfo").and_then(|info| info.get("name")).and_then(Value::as_str);
        self.set_loading(name == Some("rust-analyzer"));
        self.ready = true;
        self.outbox.send(json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));

        for message in std::mem::take(&mut self.queued) {
            self.outbox.send(message);
        }

        vec![LspEvent::Ready]
    }
}

fn answer(pending: Pending, result: &Value) -> LspEvent {
    match pending.request {
        Request::Completion => LspEvent::Completions { items: parse::completions(result), incomplete: parse::is_incomplete(result), pending },
        Request::ResolveCompletion => LspEvent::Resolved { edits: result.get("additionalTextEdits").map(parse::text_edits).unwrap_or_default(), pending },
        Request::Hover => LspEvent::Hover { text: parse::hover(result), pending },
        Request::Highlights => LspEvent::Highlights { ranges: parse::highlights(result), pending },
        Request::PrepareCalls | Request::IncomingCalls | Request::OutgoingCalls => LspEvent::Calls { items: parse::calls(result), pending },
        Request::PrepareTypes | Request::Supertypes | Request::Subtypes => LspEvent::Calls { items: parse::calls(result), pending },
        Request::Definition | Request::References | Request::Implementation | Request::Implemented | Request::TypeDefinition => {
            LspEvent::Locations { locations: parse::locations(result), pending }
        }
        Request::Symbols => LspEvent::Symbols { symbols: parse::symbols(result, &pending.path), pending },
        Request::Formatting => {
            let files = vec![FileEdits { path: pending.path.clone(), edits: parse::text_edits(result) }];
            LspEvent::Edits { files, pending }
        }
        Request::Rename | Request::RenameFiles => LspEvent::Edits { files: parse::workspace_edit(result), pending },
        Request::CodeAction | Request::OrganizeImports => LspEvent::Actions { actions: parse::code_actions(result), pending },
        Request::SignatureHelp => LspEvent::Signature { info: parse::signature(result), pending },
        Request::WorkspaceSymbols => LspEvent::Symbols { symbols: parse::symbols(result, ""), pending },
        Request::ExecuteCommand => LspEvent::Done { pending },
        Request::InlayHints => LspEvent::Hints { hints: parse::inlay_hints(result), pending },
        Request::SemanticTokens => LspEvent::Tokens { tokens: Vec::new(), pending },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LspPosition;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Sent(Rc<RefCell<Vec<Value>>>);

    impl Outbox for Sent {
        fn send(&self, message: Value) {
            self.0.borrow_mut().push(message);
        }
    }

    impl Sent {
        fn methods(&self) -> Vec<String> {
            self.0.borrow().iter().map(|message| message["method"].as_str().unwrap_or("<response>").to_string()).collect()
        }
    }

    fn started(sync: Value) -> (LanguageServer, Sent) {
        let sent = Sent::default();
        let mut server = LanguageServer::new(Box::new(sent.clone()), Some("/w"), 7);
        server.did_open("/w/a.c", "c", "int x;");
        assert_eq!(sent.methods(), ["initialize"], "nothing else leaves before the handshake ends");
        let capabilities = json!({ "textDocumentSync": sync, "completionProvider": { "triggerCharacters": [".", ">"] } });
        let events = server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "result": { "capabilities": capabilities } }));
        assert_eq!(events, [LspEvent::Ready]);
        (server, sent)
    }

    #[test]
    fn a_server_that_loads_the_project_is_behind_after_an_edit() {
        let mut server = LanguageServer::new(Box::new(Sent::default()), Some("/w"), 7);
        server.did_open("/w/a.rs", "rust", "int x;");
        server.did_open("/w/b.rs", "rust", "");
        server.handle(&json!({ "id": 1, "result": { "serverInfo": { "name": "rust-analyzer" } } }));
        assert!(!server.is_behind(Request::Formatting, "/w/a.rs"), "it read the file as it is");
        server.did_change("/w/a.rs", &[change()], String::new);
        assert!(server.is_behind(Request::Formatting, "/w/a.rs") && !server.is_behind(Request::Formatting, "/w/b.rs"));
        assert!(server.is_behind(Request::Rename, "/w/b.rs"), "a rename changes other files too");
        assert!(!server.is_behind(Request::Hover, "/w/a.rs"));
        server.handle(&json!({ "method": "experimental/serverStatus", "params": { "health": "ok", "quiescent": true } }));
        server.did_change("/w/a.rs", &[change()], String::new);
        assert!(!server.is_behind(Request::Formatting, "/w/a.rs"));
    }

    #[test]
    fn an_answer_for_an_older_text_is_told_apart() {
        let (mut server, _) = started(json!(2));
        let id = server.request(Request::Formatting, "/w/a.c", json!({}));
        let pending = server.pending[&id].clone();
        assert!(server.is_current(&pending));
        server.did_change("/w/a.c", &[change()], String::new);
        assert!(!server.is_current(&pending));
    }

    #[test]
    fn other_servers_are_never_behind() {
        let (mut server, _) = started(json!(2));
        server.did_change("/w/a.c", &[change()], String::new);
        assert!(!server.is_behind(Request::Formatting, "/w/a.c"));
    }

    fn change() -> Change {
        Change {
            start_char: 4,
            old_end_char: 5,
            new_end_char: 5,
            start_byte: 4,
            old_end_byte: 5,
            new_end_byte: 5,
            start_point: Default::default(),
            old_end_point: Default::default(),
            new_end_point: Default::default(),
            start_utf16: aide_text::Point::new(0, 4),
            old_end_utf16: aide_text::Point::new(0, 5),
            text: "y".into(),
        }
    }

    #[test]
    fn handshake_flushes_queued_messages() {
        let (server, sent) = started(json!(2));
        assert_eq!(sent.methods(), ["initialize", "initialized", "textDocument/didOpen"]);
        assert!(server.is_ready());
        assert_eq!(server.trigger_characters(), [".", ">"]);
    }

    #[test]
    fn syncs_incrementally_or_in_full() {
        let (mut server, sent) = started(json!({ "openClose": true, "change": 2 }));
        server.did_change("/w/a.c", &[change()], || unreachable!("incremental sync needs no full text"));
        let message = sent.0.borrow().last().cloned().unwrap();
        assert_eq!(message["params"]["textDocument"]["version"], 2);
        assert_eq!(message["params"]["contentChanges"][0]["range"]["start"]["character"], 4);
        let (mut server, sent) = started(json!(1));
        server.did_change("/w/a.c", &[change()], || "int y;".to_string());
        assert_eq!(sent.0.borrow().last().unwrap()["params"]["contentChanges"][0]["text"], "int y;");
        server.did_change("/w/unopened.c", &[change()], || unreachable!());
    }

    #[test]
    fn matches_responses_to_requests() {
        let (mut server, sent) = started(json!(2));
        server.request(Request::Hover, "/w/a.c", params::text_document_position("/w/a.c", LspPosition { line: 0, character: 4 }));
        let id = sent.0.borrow().last().unwrap()["id"].clone();
        let events = server.handle(&json!({ "jsonrpc": "2.0", "id": id, "result": { "contents": "int x" } }));
        let pending = Pending { id: 2, request: Request::Hover, path: "/w/a.c".into(), version: 1 };
        assert_eq!(events, [LspEvent::Hover { pending: pending.clone(), text: Some("int x".into()) }]);
        assert!(server.handle(&json!({ "jsonrpc": "2.0", "id": id, "result": null })).is_empty(), "answered once");
        server.request(Request::Rename, "/w/a.c", Value::Null);
        let id = sent.0.borrow().last().unwrap()["id"].clone();
        let events = server.handle(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -1, "message": "cannot rename" } }));
        assert!(matches!(&events[0], LspEvent::Failed { message, .. } if message == "cannot rename"));
    }

    #[test]
    fn answers_server_requests_and_reports_diagnostics() {
        let (mut server, sent) = started(json!(2));
        server.handle(&json!({ "jsonrpc": "2.0", "id": "cfg-1", "method": "workspace/configuration", "params": { "items": [{}, {}] } }));
        assert_eq!(sent.0.borrow().last().unwrap(), &json!({ "jsonrpc": "2.0", "id": "cfg-1", "result": [null, null] }));
        let refresh = server.handle(&json!({ "jsonrpc": "2.0", "id": 8, "method": "workspace/inlayHint/refresh" }));
        assert_eq!(refresh, [LspEvent::Refresh]);
        let id = server.request(Request::InlayHints, "/w/a.c", json!({}));
        let busy = server.handle(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32801, "message": "content modified" } }));
        assert!(matches!(&busy[..], [LspEvent::Failed { unsupported: false, .. }]));
        let id = server.request(Request::InlayHints, "/w/a.c", json!({}));
        let missing = server.handle(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "no such method" } }));
        assert!(matches!(&missing[..], [LspEvent::Failed { unsupported: true, .. }]));
        let events =
            server.handle(&json!({ "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": { "uri": "file:///w/a.c", "diagnostics": [] } }));
        assert_eq!(events, [LspEvent::Diagnostics { path: "/w/a.c".into(), items: Vec::new() }]);
        server.did_close("/w/a.c");
        assert!(!server.is_open("/w/a.c"));
        assert_eq!(sent.methods().last().unwrap(), "textDocument/didClose");
    }

    #[test]
    fn a_server_command_comes_back_as_an_edit_to_apply() {
        let (mut server, sent) = started(json!(2));
        let id = server.request(Request::ExecuteCommand, "/w/a.c", crate::params::execute_command(&json!({ "command": "tweak", "arguments": [7] })));
        let edit = json!({ "changes": { "file:///w/a.c": [{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } }, "newText": "long" }] } });
        let events = server.handle(&json!({ "jsonrpc": "2.0", "id": 99, "method": "workspace/applyEdit", "params": { "edit": edit } }));
        assert!(matches!(&events[..], [LspEvent::ApplyEdit { files }] if files[0].path == "/w/a.c" && files[0].edits[0].text == "long"));
        assert_eq!(sent.0.borrow().last().unwrap()["result"]["applied"], true);
        let done = server.handle(&json!({ "jsonrpc": "2.0", "id": id, "result": null }));
        assert!(matches!(&done[..], [LspEvent::Done { .. }]));
        assert_eq!(sent.0.borrow().iter().rev().nth(1).unwrap()["params"]["command"], "tweak");
    }

    #[test]
    fn semantic_tokens_are_named_by_the_servers_legend() {
        let sent = Sent::default();
        let mut server = LanguageServer::new(Box::new(sent.clone()), Some("/w"), 1);
        let capabilities = json!({ "semanticTokensProvider": { "legend": { "tokenTypes": ["macro", "parameter"], "tokenModifiers": [] }, "full": true } });
        server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "result": { "capabilities": capabilities } }));
        let id = server.request(Request::SemanticTokens, "/w/a.c", json!({ "textDocument": crate::params::text_document("/w/a.c") }));
        let events = server.handle(&json!({ "jsonrpc": "2.0", "id": id, "result": { "data": [0, 2, 5, 1, 0] } }));
        assert!(matches!(&events[..], [LspEvent::Tokens { tokens, .. }] if tokens[0].kind == "parameter" && tokens[0].length == 5));
    }

    #[test]
    fn the_end_of_background_work_is_reported() {
        let (mut server, _) = started(json!(2));
        let progress =
            |kind: &str| json!({ "jsonrpc": "2.0", "method": "$/progress", "params": { "token": "backgroundIndexProgress", "value": { "kind": kind } } });
        assert!(server.handle(&progress("begin")).is_empty());
        assert!(matches!(&server.handle(&progress("end"))[..], [LspEvent::WorkDone]));
    }
}
