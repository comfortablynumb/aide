//! Parsers from protocol JSON into the client's own types. Servers differ
//! in which of several allowed shapes they answer with; all are accepted.

use crate::types::{
    CallItem, CodeAction, CompletionItem, Diagnostic, DiagnosticSeverity, Fate, FileEdits, InlayHint, Inserts, LspLocation, LspPosition, LspRange,
    SemanticToken, SignatureInfo, SymbolInfo, TextEdit,
};
use crate::uri::uri_to_path;
use serde_json::Value;

fn position(value: &Value) -> Option<LspPosition> {
    Some(LspPosition { line: value.get("line")?.as_u64()? as usize, character: value.get("character")?.as_u64()? as usize })
}

pub fn range(value: &Value) -> Option<LspRange> {
    Some(LspRange { start: position(value.get("start")?)?, end: position(value.get("end")?)? })
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub fn diagnostics(params: &Value) -> Option<(String, Vec<Diagnostic>)> {
    let path = uri_to_path(params.get("uri")?.as_str()?)?;
    Some((path, problems(Some(params.get("diagnostics")?))))
}

pub fn problems(items: Option<&Value>) -> Vec<Diagnostic> {
    items.and_then(Value::as_array).into_iter().flatten().filter_map(diagnostic).collect()
}

fn diagnostic(value: &Value) -> Option<Diagnostic> {
    let severity = match value.get("severity").and_then(Value::as_u64) {
        Some(2) => DiagnosticSeverity::Warning,
        Some(3) => DiagnosticSeverity::Info,
        Some(4) => DiagnosticSeverity::Hint,
        _ => DiagnosticSeverity::Error,
    };
    Some(Diagnostic { range: range(value.get("range")?)?, severity, message: text(value, "message"), source: text(value, "source") })
}

/// A `CompletionList` or a bare array of items.
pub fn completions(result: &Value) -> Vec<CompletionItem> {
    let items = result.get("items").unwrap_or(result);
    items.as_array().into_iter().flatten().filter_map(completion).collect()
}

fn completion(value: &Value) -> Option<CompletionItem> {
    let label = value.get("label")?.as_str()?.trim().to_string();
    let edit = value.get("textEdit").and_then(|edit| {
        let range = range(edit.get("range").or_else(|| edit.get("replace"))?)?;
        Some(TextEdit { range, text: text(edit, "newText") })
    });
    let or_label = |key: &str| value.get(key).and_then(Value::as_str).map_or_else(|| label.clone(), str::to_string);

    let extra_edits = value.get("additionalTextEdits").map(text_edits).unwrap_or_default();
    let unresolved = extra_edits.is_empty() && value.get("data").is_some_and(|data| !data.is_null());

    Some(CompletionItem {
        inserts: if value.get("insertTextFormat").and_then(Value::as_u64) == Some(2) { Inserts::Template } else { Inserts::Text },
        extra_edits,
        resolve: unresolved.then(|| without_documentation(value)),
        detail: text(value, "detail"),
        kind: completion_kind(value.get("kind").and_then(Value::as_u64).unwrap_or(0)),
        insert_text: or_label("insertText"),
        edit,
        sort_text: or_label("sortText"),
        filter_text: or_label("filterText"),
        label,
    })
}

/// The documentation is by far the largest part of an item, and a server
/// does not need its own back.
fn without_documentation(item: &Value) -> Value {
    let fields = item.as_object().into_iter().flatten().filter(|(name, _)| *name != "documentation");
    Value::Object(fields.map(|(name, value)| (name.clone(), value.clone())).collect())
}

/// Whether the server left items out that a longer word would show.
pub fn is_incomplete(result: &Value) -> bool {
    result.get("isIncomplete").and_then(Value::as_bool).unwrap_or(false)
}

fn completion_kind(kind: u64) -> &'static str {
    match kind {
        2 => "method",
        3 => "function",
        4 => "constructor",
        5 => "field",
        6 => "variable",
        7 => "class",
        8 => "interface",
        9 => "module",
        10 => "property",
        13 => "enum",
        14 => "keyword",
        15 => "snippet",
        17 => "file",
        20 => "enum member",
        21 => "constant",
        22 => "struct",
        25 => "type parameter",
        _ => "text",
    }
}

/// Hover contents: a string, a `MarkupContent`, or (an array of) `MarkedString`.
pub fn hover(result: &Value) -> Option<String> {
    let contents = result.get("contents")?;
    let text = match contents {
        Value::Array(parts) => parts.iter().filter_map(marked_string).collect::<Vec<_>>().join("\n\n"),
        other => marked_string(other)?,
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn marked_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        other => other.get("value").and_then(Value::as_str).map(str::to_string),
    }
}

/// A `Location`, an array of them, or an array of `LocationLink`.
pub fn locations(result: &Value) -> Vec<LspLocation> {
    match result {
        Value::Array(items) => items.iter().filter_map(location).collect(),
        Value::Null => Vec::new(),
        single => location(single).into_iter().collect(),
    }
}

fn location(value: &Value) -> Option<LspLocation> {
    let uri = value.get("uri").or_else(|| value.get("targetUri"))?.as_str()?;
    let range = range(value.get("range").or_else(|| value.get("targetSelectionRange"))?)?;
    Some(LspLocation { path: uri_to_path(uri)?, range })
}

/// `DocumentHighlight[]`.
pub fn highlights(result: &Value) -> Vec<LspRange> {
    result.as_array().into_iter().flatten().filter_map(|item| range(item.get("range")?)).collect()
}

/// The items of a call hierarchy, or the calls to or from one. A caller
/// is where it makes its first call.
pub fn calls(result: &Value) -> Vec<CallItem> {
    result.as_array().into_iter().flatten().filter_map(call).collect()
}

fn call(value: &Value) -> Option<CallItem> {
    let raw = value.get("from").or_else(|| value.get("to")).unwrap_or(value);
    let first_call = value.get("from").and_then(|_| value.get("fromRanges")?.get(0));
    let range = range(first_call.or_else(|| raw.get("selectionRange"))?)?;
    let kind = symbol_kind(raw.get("kind").and_then(Value::as_u64).unwrap_or(0));
    Some(CallItem { name: text(raw, "name"), kind, detail: text(raw, "detail"), path: uri_to_path(raw.get("uri")?.as_str()?)?, range, raw: raw.clone() })
}

pub fn text_edits(result: &Value) -> Vec<TextEdit> {
    result.as_array().into_iter().flatten().filter_map(text_edit).collect()
}

fn text_edit(value: &Value) -> Option<TextEdit> {
    Some(TextEdit { range: range(value.get("range")?)?, text: text(value, "newText") })
}

/// A `WorkspaceEdit` with either `changes` or `documentChanges`; a file
/// that is mentioned several times is listed once.
pub fn workspace_edit(result: &Value) -> Vec<FileEdits> {
    let changes = result.get("changes").and_then(Value::as_object).into_iter().flatten();
    let texts = changes.filter_map(|(uri, edits)| Some(FileEdits::new(uri_to_path(uri)?, text_edits(edits))));
    let steps = result.get("documentChanges").and_then(Value::as_array).into_iter().flatten().filter_map(document_change);
    let mut files: Vec<FileEdits> = Vec::new();

    for file in texts.chain(steps) {
        match files.iter_mut().find(|known| known.path == file.path) {
            Some(known) => {
                known.edits.extend(file.edits);
                known.fate = if file.fate == Fate::Stays { std::mem::take(&mut known.fate) } else { file.fate };
            }
            None => files.push(file),
        }
    }

    files
}

/// Edits of a document, or a file that is made or gets another path.
fn document_change(change: &Value) -> Option<FileEdits> {
    let path = |key: &str| change.get(key).and_then(Value::as_str).and_then(uri_to_path);

    match change.get("kind").and_then(Value::as_str) {
        Some("create") => Some(FileEdits { fate: Fate::IsNew, ..FileEdits::new(path("uri")?, Vec::new()) }),
        Some("rename") => Some(FileEdits { fate: Fate::MovesTo(path("newUri")?), ..FileEdits::new(path("oldUri")?, Vec::new()) }),
        Some(_) => None,
        None => {
            let uri = change.get("textDocument").and_then(|document| document.get("uri")).and_then(Value::as_str);
            Some(FileEdits::new(uri.and_then(uri_to_path)?, change.get("edits").map(text_edits).unwrap_or_default()))
        }
    }
}

/// `DocumentSymbol[]` (hierarchical) or `SymbolInformation[]` (flat).
pub fn symbols(result: &Value, path: &str) -> Vec<SymbolInfo> {
    let mut found = Vec::new();

    for item in result.as_array().into_iter().flatten() {
        collect_symbol(item, path, 0, &mut found);
    }

    found
}

fn collect_symbol(value: &Value, path: &str, depth: usize, found: &mut Vec<SymbolInfo>) {
    let flat = value.get("location").and_then(location);
    let nested = value.get("selectionRange").and_then(range).map(|range| LspLocation { path: path.to_string(), range });

    if let Some(location) = flat.or(nested) {
        let kind = symbol_kind(value.get("kind").and_then(Value::as_u64).unwrap_or(0));
        let detail = value.get("detail").or_else(|| value.get("containerName")).and_then(Value::as_str).unwrap_or_default();
        found.push(SymbolInfo { name: text(value, "name"), kind, detail: detail.to_string(), depth, location });
    }

    for child in value.get("children").and_then(Value::as_array).into_iter().flatten() {
        collect_symbol(child, path, depth + 1, found);
    }
}

fn symbol_kind(kind: u64) -> &'static str {
    match kind {
        2 => "module",
        3 => "namespace",
        5 => "class",
        6 => "method",
        8 => "field",
        9 => "constructor",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        22 => "enum member",
        23 => "struct",
        26 => "type parameter",
        _ => "symbol",
    }
}

/// `(Command | CodeAction)[]`.
pub fn code_actions(result: &Value) -> Vec<CodeAction> {
    result.as_array().into_iter().flatten().filter_map(code_action).collect()
}

fn code_action(value: &Value) -> Option<CodeAction> {
    let title = value.get("title")?.as_str()?.to_string();
    let bare_command = value.get("command").filter(|command| command.is_string()).map(|_| value.clone());
    let command = bare_command.or_else(|| value.get("command").filter(|command| command.is_object()).cloned());
    let files = value.get("edit").map(workspace_edit).unwrap_or_default();
    Some(CodeAction { title, kind: text(value, "kind"), files, command })
}

/// The active signature of a `SignatureHelp`, with its active parameter.
pub fn signature(result: &Value) -> Option<SignatureInfo> {
    let index = |key: &str, from: &Value| from.get(key).and_then(Value::as_u64).map(|index| index as usize);
    let signatures = result.get("signatures")?.as_array()?;
    let chosen = signatures.get(index("activeSignature", result).unwrap_or(0)).or_else(|| signatures.first())?;
    let label = chosen.get("label")?.as_str()?.to_string();
    let parameter = index("activeParameter", chosen).or_else(|| index("activeParameter", result)).unwrap_or(0);
    let parameters = chosen.get("parameters").and_then(Value::as_array);
    let active = parameters.and_then(|parameters| parameters.get(parameter)).and_then(|parameter| parameter_range(parameter.get("label")?, &label));
    Some(SignatureInfo { label, active })
}

/// A parameter label is its text or its UTF-16 offsets in the signature.
fn parameter_range(parameter: &Value, label: &str) -> Option<(usize, usize)> {
    if let Some(name) = parameter.as_str() {
        let start = label.find(name)?;
        let chars = |bytes: usize| label[..bytes].chars().count();
        return Some((chars(start), chars(start + name.len())));
    }

    let offsets = parameter.as_array()?;
    let utf16_to_char = |target: u64| {
        let mut units = 0;
        label
            .chars()
            .take_while(|character| {
                units += character.len_utf16() as u64;
                units <= target
            })
            .count()
    };
    Some((utf16_to_char(offsets.first()?.as_u64()?), utf16_to_char(offsets.get(1)?.as_u64()?)))
}

/// `InlayHint[]`; label parts are joined and padding becomes spaces.
pub fn inlay_hints(result: &Value) -> Vec<InlayHint> {
    result.as_array().into_iter().flatten().filter_map(inlay_hint).collect()
}

fn inlay_hint(value: &Value) -> Option<InlayHint> {
    let position = position(value.get("position")?)?;
    let label = value.get("label")?;
    let parts = label.as_array().map(|parts| parts.iter().filter_map(|part| part.get("value")?.as_str()).collect::<String>());
    let text = parts.or_else(|| label.as_str().map(str::to_string))?;
    let padded = |key: &str| if value.get(key).and_then(Value::as_bool) == Some(true) { " " } else { "" };
    Some(InlayHint { position, label: format!("{}{text}{}", padded("paddingLeft"), padded("paddingRight")) })
}

/// Decodes `SemanticTokens.data`: five numbers per token, positions
/// relative to the token before; `legend` names the token types.
pub fn semantic_tokens(result: &Value, legend: &[String]) -> Vec<SemanticToken> {
    let numbers: Vec<usize> =
        result.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).map(|number| number as usize).collect();
    let (mut line, mut character) = (0, 0);
    let mut tokens = Vec::with_capacity(numbers.len() / 5);

    for token in numbers.as_chunks::<5>().0 {
        character = if token[0] == 0 { character + token[1] } else { token[1] };
        line += token[0];

        if let Some(kind) = legend.get(token[3]) {
            tokens.push(SemanticToken { start: LspPosition { line, character }, length: token[2], kind: kind.clone() });
        }
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callers_are_where_they_call_and_callees_where_they_begin() {
        let at = |line: usize| serde_json::json!({ "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 3 } });
        let item = serde_json::json!({ "name": "run", "kind": 12, "uri": "file:///w/a.rs", "range": at(1), "selectionRange": at(2), "data": 5 });
        let lines = |value: serde_json::Value| {
            calls(&value).iter().map(|call| (call.name.clone(), call.range.start.line, call.raw["data"].clone())).collect::<Vec<_>>()
        };
        let expected = |line: usize| vec![("run".to_string(), line, serde_json::json!(5))];
        assert_eq!(lines(serde_json::json!([item])), expected(2));
        assert_eq!(lines(serde_json::json!([{ "from": item, "fromRanges": [at(7), at(9)] }])), expected(7));
        assert_eq!(lines(serde_json::json!([{ "to": item, "fromRanges": [at(7)] }])), expected(2));
        assert!(calls(&Value::Null).is_empty());
        assert_eq!(highlights(&serde_json::json!([{ "range": at(4), "kind": 2 }]))[0].start.line, 4);
    }
    use serde_json::json;

    fn r(a: usize, b: usize, c: usize, d: usize) -> Value {
        json!({ "start": { "line": a, "character": b }, "end": { "line": c, "character": d } })
    }

    #[test]
    fn parses_diagnostics() {
        let params = json!({ "uri": "file:///C:/w/a.c", "diagnostics": [{ "range": r(1, 2, 1, 5), "severity": 2, "message": "unused", "source": "clang" }, { "range": r(3, 0, 3, 1), "message": "bad" }] });
        let (path, items) = diagnostics(&params).unwrap();
        assert_eq!(path, "C:/w/a.c");
        assert_eq!((items[0].severity, items[0].range.start.character), (DiagnosticSeverity::Warning, 2));
        assert_eq!(items[1].severity, DiagnosticSeverity::Error);
    }

    #[test]
    fn parses_completions_in_both_shapes() {
        let list = json!({ "isIncomplete": false, "items": [{ "label": " printf(const char *)", "kind": 3, "insertText": "printf", "textEdit": { "range": r(0, 0, 0, 2), "newText": "printf" } }] });
        let items = completions(&list);
        assert_eq!((items[0].label.as_str(), items[0].kind, items[0].insert_text.as_str()), ("printf(const char *)", "function", "printf"));
        assert_eq!(items[0].edit.as_ref().unwrap().text, "printf");
        assert_eq!(completions(&json!([{ "label": "x" }]))[0].filter_text, "x");
        assert!(completions(&Value::Null).is_empty());
        assert!(is_incomplete(&json!({ "isIncomplete": true, "items": [] })) && !is_incomplete(&json!([])));
    }

    #[test]
    fn completions_carry_their_import_or_what_to_ask_for_it_with() {
        let position = json!({ "line": 0, "character": 0 });
        let import = json!([{ "range": { "start": position, "end": position }, "newText": "import \"os\"\n" }]);
        let items = completions(&json!([
            { "label": "Exit", "additionalTextEdits": import, "data": 1 },
            { "label": "HashMap", "documentation": "long", "data": { "id": 7 } },
            { "label": "plain" },
        ]));
        assert_eq!((items[0].extra_edits[0].text.as_str(), &items[0].resolve), ("import \"os\"\n", &None));
        assert_eq!(items[1].resolve, Some(json!({ "label": "HashMap", "data": { "id": 7 } })));
        assert!(items[2].extra_edits.is_empty() && items[2].resolve.is_none());
    }

    #[test]
    fn parses_hover_shapes() {
        assert_eq!(hover(&json!({ "contents": { "kind": "plaintext", "value": " int x " } })).as_deref(), Some("int x"));
        assert_eq!(hover(&json!({ "contents": ["a", { "language": "c", "value": "b" }] })).as_deref(), Some("a\n\nb"));
        assert_eq!(hover(&json!({ "contents": "" })), None);
    }

    #[test]
    fn parses_locations_and_links() {
        assert_eq!(locations(&json!({ "uri": "file:///w/a.c", "range": r(1, 0, 1, 3) }))[0].path, "/w/a.c");
        let links = locations(&json!([{ "targetUri": "file:///w/b.h", "targetSelectionRange": r(4, 7, 4, 11), "targetRange": r(4, 0, 5, 0) }]));
        assert_eq!((links[0].path.as_str(), links[0].range.start.character), ("/w/b.h", 7));
        assert!(locations(&Value::Null).is_empty());
    }

    #[test]
    fn parses_workspace_edits_and_symbols() {
        let edit = json!({ "changes": { "file:///w/a.c": [{ "range": r(0, 0, 0, 1), "newText": "y" }] }, "documentChanges": [{ "textDocument": { "uri": "file:///w/b.c", "version": 1 }, "edits": [{ "range": r(2, 0, 2, 1), "newText": "y" }] }] });
        let files = workspace_edit(&edit);
        assert_eq!(files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["/w/a.c", "/w/b.c"]);
        let outline = json!([{ "name": "S", "kind": 23, "range": r(0, 0, 3, 1), "selectionRange": r(0, 7, 0, 8), "children": [{ "name": "f", "kind": 8, "range": r(1, 0, 1, 5), "selectionRange": r(1, 4, 1, 5) }] }]);
        let found = symbols(&outline, "/w/a.c");
        assert_eq!(found.iter().map(|symbol| (symbol.name.as_str(), symbol.kind, symbol.depth)).collect::<Vec<_>>(), [("S", "struct", 0), ("f", "field", 1)]);
        let flat = json!([{ "name": "main", "kind": 12, "location": { "uri": "file:///w/m.c", "range": r(5, 4, 5, 8) }, "containerName": "m" }]);
        assert_eq!(symbols(&flat, "/ignored")[0].location.path, "/w/m.c");
    }

    #[test]
    fn a_workspace_edit_may_make_and_move_files() {
        let insert = json!({ "textDocument": { "uri": "file:///w/new.rs", "version": null }, "edits": [{ "range": r(0, 0, 0, 0), "newText": "fn a() {}" }] });
        let old = json!({ "textDocument": { "uri": "file:///w/a.rs", "version": 1 }, "edits": [{ "range": r(2, 0, 2, 1), "newText": ";" }] });
        let more = json!({ "textDocument": { "uri": "file:///w/a.rs", "version": 1 }, "edits": [{ "range": r(5, 0, 5, 1), "newText": "" }] });
        let moved = json!({ "kind": "rename", "oldUri": "file:///w/b.rs", "newUri": "file:///w/c.rs" });
        let files = workspace_edit(
            &json!({ "documentChanges": [{ "kind": "create", "uri": "file:///w/new.rs" }, insert, old, more, moved, { "kind": "delete", "uri": "file:///w/d.rs" }] }),
        );
        let shown: Vec<(&str, usize, &Fate)> = files.iter().map(|file| (file.path.as_str(), file.edits.len(), &file.fate)).collect();
        assert_eq!(shown, [("/w/new.rs", 1, &Fate::IsNew), ("/w/a.rs", 2, &Fate::Stays), ("/w/b.rs", 0, &Fate::MovesTo("/w/c.rs".into()))]);
        assert!(!files[0].is_empty() && !files[2].is_empty() && FileEdits::new("/w/x", Vec::new()).is_empty());
    }

    #[test]
    fn parses_code_actions_with_edits_and_commands() {
        let edit = json!({ "changes": { "file:///w/a.c": [{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } }, "newText": "x" }] } });
        let result = json!([
            { "title": "Fix it", "kind": "quickfix", "edit": edit },
            { "title": "Extract", "kind": "refactor", "command": { "title": "Extract", "command": "tweak", "arguments": [1] } },
            { "title": "Bare", "command": "do.it", "arguments": [] },
        ]);
        let actions = code_actions(&result);
        assert_eq!(actions.len(), 3);
        assert_eq!((actions[0].title.as_str(), actions[0].kind.as_str(), actions[0].files[0].edits.len()), ("Fix it", "quickfix", 1));
        assert_eq!(actions[1].command.as_ref().unwrap()["command"], "tweak");
        assert_eq!(actions[2].command.as_ref().unwrap()["command"], "do.it");
    }

    #[test]
    fn parses_the_active_signature_parameter() {
        let parameters = json!([{ "label": "const double *values" }, { "label": [27, 39] }]);
        let result =
            json!({ "signatures": [{ "label": "mean(const double *values, size_t count) -> double", "parameters": parameters }], "activeParameter": 1 });
        let info = signature(&result).unwrap();
        assert_eq!(info.active, Some((27, 39)));
        assert_eq!(&info.label[27..39], "size_t count");
        assert_eq!(signature(&json!({ "signatures": [] })), None);
    }

    #[test]
    fn parses_inlay_hints_with_parts_and_padding() {
        let result = json!([
            { "position": { "line": 2, "character": 9 }, "label": "values:", "paddingRight": true },
            { "position": { "line": 3, "character": 4 }, "label": [{ "value": ": " }, { "value": "i32" }], "paddingLeft": true },
        ]);
        let hints = inlay_hints(&result);
        assert_eq!((hints[0].position.line, hints[0].label.as_str()), (2, "values: "));
        assert_eq!(hints[1].label, " : i32");
    }

    #[test]
    fn decodes_relative_semantic_tokens() {
        let legend = ["variable".to_string(), "parameter".to_string()];
        let tokens = semantic_tokens(&json!({ "data": [2, 4, 3, 1, 0, 0, 5, 2, 0, 0, 1, 0, 6, 9, 0] }), &legend);
        let seen: Vec<(usize, usize, usize, &str)> =
            tokens.iter().map(|token| (token.start.line, token.start.character, token.length, token.kind.as_str())).collect();
        assert_eq!(seen, [(2, 4, 3, "parameter"), (2, 9, 2, "variable")]);
    }
}
