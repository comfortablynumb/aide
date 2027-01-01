//! Builders for request and notification parameters.

use crate::types::{CallItem, Diagnostic, DiagnosticSeverity, LspPosition, LspRange};
use crate::uri::path_to_uri;
use aide_text::Change;
use serde_json::{json, Value};

pub fn initialize(root: Option<&str>, process_id: u32) -> Value {
    let root_uri = root.map(path_to_uri);
    let folders = root.map(|root| json!([{ "uri": path_to_uri(root), "name": aide_workspace::file_name_of(root) }]));

    json!({
        "processId": process_id,
        "clientInfo": { "name": "AIDE", "version": env!("CARGO_PKG_VERSION") },
        "rootUri": root_uri,
        "workspaceFolders": folders,
        "capabilities": {
            "general": { "positionEncodings": ["utf-16"] },
            "textDocument": {
                "synchronization": { "didSave": true },
                "publishDiagnostics": { "relatedInformation": false },
                "completion": { "completionItem": { "snippetSupport": false, "documentationFormat": ["plaintext"], "resolveSupport": { "properties": ["additionalTextEdits"] } } },
                "hover": { "contentFormat": ["plaintext", "markdown"] },
                "definition": { "linkSupport": true },
                "references": {},
                "implementation": { "linkSupport": true },
                "typeDefinition": { "linkSupport": true },
                "documentHighlight": {},
                "callHierarchy": {},
                "typeHierarchy": {},
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                "formatting": {},
                "rename": { "prepareSupport": false },
                "inlayHint": {},
                "semanticTokens": {
                    "requests": { "full": true },
                    "formats": ["relative"],
                    "tokenModifiers": [],
                    "tokenTypes": ["namespace", "type", "class", "enum", "interface", "struct", "typeParameter", "parameter", "variable", "property", "enumMember", "function", "method", "macro"],
                },
                "signatureHelp": { "signatureInformation": { "parameterInformation": { "labelOffsetSupport": true } } },
                "codeAction": { "codeActionLiteralSupport": { "codeActionKind": { "valueSet": ["quickfix", "refactor", "source"] } } },
            },
            "window": { "workDoneProgress": true },
            "experimental": { "serverStatusNotification": true },
            "workspace": {
                "workspaceFolders": true,
                "applyEdit": true,
                "symbol": {},
                "fileOperations": { "willRename": true },
                "workspaceEdit": { "documentChanges": true, "resourceOperations": ["create", "rename"] },
                "inlayHint": { "refreshSupport": true },
                "semanticTokens": { "refreshSupport": true },
            },
        },
    })
}

pub fn text_document(path: &str) -> Value {
    json!({ "uri": path_to_uri(path) })
}

/// `{ textDocument, position }`, the parameters of most requests.
pub fn text_document_position(path: &str, position: LspPosition) -> Value {
    json!({ "textDocument": text_document(path), "position": position })
}

/// Parameters of `workspace/willRenameFiles`.
pub fn rename_file(from: &str, to: &str) -> Value {
    json!({ "files": [{ "oldUri": path_to_uri(from), "newUri": path_to_uri(to) }] })
}

pub fn did_open(path: &str, language_id: &str, text: &str) -> Value {
    json!({ "textDocument": { "uri": path_to_uri(path), "languageId": language_id, "version": 1, "text": text } })
}

/// Incremental content changes, replayed in order by the server.
pub fn did_change_incremental(path: &str, version: u64, changes: &[Change]) -> Value {
    let changes: Vec<Value> = changes
        .iter()
        .map(|change| {
            let start = json!({ "line": change.start_utf16.line, "character": change.start_utf16.column });
            let end = json!({ "line": change.old_end_utf16.line, "character": change.old_end_utf16.column });
            json!({ "range": { "start": start, "end": end }, "text": change.text })
        })
        .collect();
    json!({ "textDocument": { "uri": path_to_uri(path), "version": version }, "contentChanges": changes })
}

pub fn did_change_full(path: &str, version: u64, text: &str) -> Value {
    json!({ "textDocument": { "uri": path_to_uri(path), "version": version }, "contentChanges": [{ "text": text }] })
}

pub fn formatting(path: &str, tab_size: usize, insert_spaces: bool) -> Value {
    json!({ "textDocument": text_document(path), "options": { "tabSize": tab_size, "insertSpaces": insert_spaces } })
}

pub fn rename(path: &str, position: LspPosition, new_name: &str) -> Value {
    json!({ "textDocument": text_document(path), "position": position, "newName": new_name })
}

pub fn references(path: &str, position: LspPosition) -> Value {
    json!({ "textDocument": text_document(path), "position": position, "context": { "includeDeclaration": true } })
}

/// Asks for the fixes and refactorings of a range; `diagnostics` are the
/// problems there, which servers match their fixes against.
pub fn code_action(path: &str, range: LspRange, diagnostics: &[Diagnostic]) -> Value {
    let severity = |severity: DiagnosticSeverity| match severity {
        DiagnosticSeverity::Error => 1,
        DiagnosticSeverity::Warning => 2,
        DiagnosticSeverity::Info => 3,
        DiagnosticSeverity::Hint => 4,
    };
    let diagnostics: Vec<Value> = diagnostics
        .iter()
        .map(|item| json!({ "range": item.range, "message": item.message, "severity": severity(item.severity), "source": item.source }))
        .collect();
    json!({ "textDocument": text_document(path), "range": range, "context": { "diagnostics": diagnostics } })
}

/// Asks for the actions of one kind, e.g. `source.organizeImports`.
pub fn code_action_of_kind(path: &str, range: LspRange, kind: &str) -> Value {
    json!({ "textDocument": text_document(path), "range": range, "context": { "diagnostics": [], "only": [kind] } })
}

/// `workspace/executeCommand` parameters from a `Command` object.
pub fn execute_command(command: &Value) -> Value {
    json!({ "command": command.get("command"), "arguments": command.get("arguments").cloned().unwrap_or_else(|| json!([])) })
}

/// Asks for the calls of a function of a call hierarchy.
pub fn call_item(item: &CallItem) -> Value {
    json!({ "item": item.raw })
}

pub fn workspace_symbol(query: &str) -> Value {
    json!({ "query": query })
}

pub fn inlay_hints(path: &str, range: LspRange) -> Value {
    json!({ "textDocument": text_document(path), "range": range })
}
