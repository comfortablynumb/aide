use super::lsp::{ask, failure, protocol_position, Query};
use super::text::tab_for;
use crate::ide::Ide;
use aide_lsp::{LspEvent, LspRange, Request};
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
struct RangeArgs {
    /// File to ask about; defaults to the active editor.
    path: Option<String>,
    /// 1-based line.
    line: usize,
    /// 1-based column.
    column: usize,
    /// End of the range (1-based); defaults to the start position.
    end_line: Option<usize>,
    end_column: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct ApplyArgs {
    /// `index` of an action returned by the last `refactor.code_actions` call.
    index: usize,
}

#[derive(Deserialize, JsonSchema)]
struct PositionArgs {
    /// File to ask about; defaults to the active editor.
    path: Option<String>,
    /// 1-based line.
    line: usize,
    /// 1-based column.
    column: usize,
}

#[derive(Deserialize, JsonSchema)]
struct SymbolArgs {
    /// Part of a symbol name.
    query: String,
    /// A file of the language whose server should answer; defaults to the active editor.
    path: Option<String>,
}

fn actions_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    let LspEvent::Actions { pending, actions } = event else {
        return Err(failure(&event));
    };
    let rows: Vec<Value> = actions
        .iter()
        .enumerate()
        .map(|(index, action)| json!({ "index": index, "title": action.title, "kind": action.kind, "edits": action.files.iter().map(|file| file.edits.len()).sum::<usize>() }))
        .collect();
    ide.store_code_actions(&pending.path, actions);
    Ok(json!(rows))
}

fn signature_result(_: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Signature { info, .. } => Ok(json!(info)),
        other => Err(failure(&other)),
    }
}

fn symbols_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    let LspEvent::Symbols { symbols, .. } = event else {
        return Err(failure(&event));
    };
    Ok(symbols
        .iter()
        .map(|symbol| json!({ "name": symbol.name, "kind": symbol.kind, "container": symbol.detail, "location": ide.location_of(&symbol.location) }))
        .collect())
}

fn hints_result(_: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    let LspEvent::Hints { hints, .. } = event else {
        return Err(failure(&event));
    };
    Ok(hints.iter().map(|hint| json!({ "line": hint.position.line + 1, "label": hint.label.trim() })).collect())
}

#[derive(Deserialize, JsonSchema)]
struct FileArgs {
    /// File to ask about; defaults to the active editor.
    path: Option<String>,
}

fn register_tools(registry: &mut Registry<Ide>) {
    let actions = ToolSpec::new(
        "refactor.code_actions",
        Level::Read,
        "Quick fixes and refactorings the language server offers at a position or range. Apply one with refactor.apply_code_action.",
    );
    registry.add_outcome(actions, |ide: &mut Ide, args: RangeArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (_, start) = protocol_position(ide, index, args.line, args.column)?;
        let (_, end) = protocol_position(ide, index, args.end_line.unwrap_or(args.line), args.end_column.unwrap_or(args.column))?;
        let params = ide.code_action_params(index, Some(LspRange { start, end })).ok_or_else(|| ToolError::failed("the buffer has no file name"))?;
        ask(ide, Query { index, request: Request::CodeAction, params, finish: actions_result })
    });
    let apply = ToolSpec::new("refactor.apply_code_action", Level::Edit, "Applies a quick fix listed by refactor.code_actions (buffers only; not saved).");
    registry.add(apply, |ide: &mut Ide, args: ApplyArgs| ide.apply_code_action(args.index).map_err(ToolError::failed));
    let signature =
        ToolSpec::new("lsp.signature_help", Level::Read, "Signature of the call around a position, with the char range of the active parameter in its label.");
    registry.add_outcome(signature, |ide: &mut Ide, args: PositionArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (path, position) = protocol_position(ide, index, args.line, args.column)?;
        ask(ide, Query { index, request: Request::SignatureHelp, params: aide_lsp::text_document_position(&path, position), finish: signature_result })
    });
    let hints = ToolSpec::new("lsp.inlay_hints", Level::Read, "Inlay hints of a file: parameter names and inferred types with the lines they are shown on.");
    registry.add_outcome(hints, |ide: &mut Ide, args: FileArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (path, start) = protocol_position(ide, index, 1, 1)?;
        let end = ide.editors.document(index).map(|document| aide_lsp::LspPosition::from_offset(document.rope(), document.rope().len_chars())).unwrap_or(start);
        ask(ide, Query { index, request: Request::InlayHints, params: aide_lsp::inlay_hints(&path, LspRange { start, end }), finish: hints_result })
    });
    let counts = ToolSpec::new(
        "nav.usage_counts",
        Level::Read,
        "Usage counts shown after the function declarations of an open file. They are counted for the functions in view, when the file is opened or saved and as it is scrolled.",
    );
    registry.add(counts, |ide: &mut Ide, args: FileArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        Ok(ide.usage_counts(index).into_iter().map(|(line, label)| json!({ "line": line, "usages": label })).collect::<Vec<_>>())
    });
    let symbols = ToolSpec::new("nav.workspace_symbols", Level::Read, "Finds functions, types and variables by name across the project.");
    registry.add_outcome(symbols, |ide: &mut Ide, args: SymbolArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        ask(ide, Query { index, request: Request::WorkspaceSymbols, params: aide_lsp::workspace_symbol(&args.query), finish: symbols_result })
    });
}

pub fn register(registry: &mut Registry<Ide>) {
    register_tools(registry);
    let fixes = ToolSpec::new("editor.show_quick_fixes", Level::Edit, "Opens the quick fix list for the caret or selection (interactive).")
        .command("Show Context Actions");
    registry.add(fixes, |ide: &mut Ide, _: NoArgs| {
        ide.request_code_actions();
        Ok(())
    });
    let info = ToolSpec::new("editor.parameter_info", Level::Edit, "Shows the signature of the call around the caret (interactive).").command("Parameter Info");
    registry.add(info, |ide: &mut Ide, _: NoArgs| {
        ide.request_signature();
        Ok(())
    });
    let symbol = ToolSpec::new("search.symbols", Level::Edit, "Opens the Go to Symbol popup in the window.").command("Go to Symbol");
    registry.add(symbol, |ide: &mut Ide, _: NoArgs| {
        ide.lsp.workspace_symbols.clear();
        super::open_popup(ide, crate::popup::PopupMode::WorkspaceSymbols);
        Ok(())
    });
}
