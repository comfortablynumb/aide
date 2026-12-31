use super::text::{tab_for, Position};
use crate::calls::Relation;
use crate::ide::Ide;
use aide_lsp::{CallItem, LspEvent, LspLocation, LspPosition, Request};
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const START_TIMEOUT_MS: u64 = 20_000;
const MAX_COMPLETIONS: usize = 50;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("lsp", "Language server features: status, hover and completions at a position.");
    registry.toolset("nav", "Code navigation: definitions, usages and file structure.");
    registry.toolset("refactor", "Semantic refactorings through the language server.");
    registry.toolset("format", "Reformat code with the language server's formatter.");
    register_commands(registry);
    register_tools(registry);
    register_navigation(registry);
}

fn command(registry: &mut Registry<Ide>, name: &str, title: &str, run: fn(&mut Ide)) {
    let spec =
        ToolSpec::new(name, Level::Edit, format!("{title} at the caret of the active editor (interactive; agents use the nav, lsp and refactor tools)."))
            .command(title);
    registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
        run(ide);
        ide.request_redraw();
        Ok(())
    });
}

#[derive(Deserialize, JsonSchema)]
struct SnippetArgs {
    /// Name of the snippet, e.g. `for`; without it a list to choose from opens.
    name: Option<String>,
}

fn register_snippets(registry: &mut Registry<Ide>) {
    let insert = "Puts a snippet at the carets, in place of what is selected. Tab then goes through its places to fill in.";
    registry.add(ToolSpec::new("editor.insert_snippet", Level::Edit, insert).command("Insert Snippet..."), |ide: &mut Ide, args: SnippetArgs| {
        match args.name {
            Some(name) => ide.insert_snippet(&name, 0).map_err(ToolError::failed),
            None => {
                super::open_popup(ide, crate::popup::PopupMode::Snippets);
                Ok(())
            }
        }
    });
    let surround = "Puts an if, a loop, a try or the like around the selected lines, or around the line of the caret. The list also has the user's snippets with $TM_SELECTED_TEXT.";
    registry.add(ToolSpec::new("editor.surround_with", Level::Edit, surround).command("Surround With..."), |ide: &mut Ide, args: SnippetArgs| {
        match args.name {
            Some(name) => ide.surround_with(&name).map_err(ToolError::failed),
            None => {
                super::open_popup(ide, crate::popup::PopupMode::Surround);
                Ok(())
            }
        }
    });
}

fn register_commands(registry: &mut Registry<Ide>) {
    register_snippets(registry);
    command(registry, "editor.complete", "Basic Code Completion", Ide::request_completion);
    command(registry, "editor.quick_documentation", "Quick Documentation", Ide::request_hover);
    command(registry, "editor.reformat", "Reformat Code", Ide::reformat);
    command(registry, "editor.reformat_selection", "Reformat Selected Lines", Ide::reformat_selection);
    command(registry, "editor.reformat_changed", "Reformat Changed Lines", Ide::reformat_changed);
    command(registry, "refactor.organize_imports", "Organize Imports", Ide::organize_imports);
    command(registry, "nav.go_to_definition", "Go to Declaration or Usages", Ide::go_to_definition);
    command(registry, "nav.go_to_implementation", "Go to Implementation", Ide::go_to_implementation);
    command(registry, "nav.go_to_type_definition", "Go to Type Definition", Ide::go_to_type_definition);
    command(registry, "nav.show_callers", "Call Hierarchy: Callers", Ide::show_callers);
    command(registry, "nav.show_callees", "Call Hierarchy: Calls Made", Ide::show_callees);
    command(registry, "nav.show_supertypes", "Type Hierarchy: Supertypes", Ide::show_supertypes);
    command(registry, "nav.show_subtypes", "Type Hierarchy: Subtypes", Ide::show_subtypes);
    command(registry, "nav.find_usages", "Find Usages", Ide::find_usages);
    command(registry, "nav.file_structure", "File Structure", Ide::file_structure);
    let check = "Runs the linter of the active file in the background; what it finds is listed with the other problems.";
    registry.add(ToolSpec::new("diagnostics.check_file", Level::Execute, check).command("Check File with Its Linter"), |ide: &mut Ide, _: NoArgs| {
        ide.check_active_file().map_err(ToolError::failed)
    });
    let on_save = "Turns the check of files when they are saved on or off, for all projects.";
    registry.add(ToolSpec::new("diagnostics.toggle_check_on_save", Level::Edit, on_save).command("Toggle Check on Save"), |ide: &mut Ide, _: NoArgs| {
        let on = ide.toggle_check_on_save().map_err(ToolError::failed)?;
        ide.set_status(if on { "Files are checked when they are saved" } else { "Files are not checked when they are saved" });
        Ok(json!({ "on": on }))
    });
    let restart = ToolSpec::new("lsp.restart", Level::Execute, "Stops every language server and starts fresh ones for the open files.")
        .command("Restart Language Servers");
    registry.add(restart, |ide: &mut Ide, _: NoArgs| {
        ide.restart_language_servers();
        Ok(())
    });
    command(registry, "refactor.rename_symbol", "Rename...", Ide::start_rename);
    command(registry, "window.toggle_usages", "Toggle Usages Tool Window", |ide| super::toggle_tool_window(ide, "usages"));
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
struct FileArgs {
    /// File to act on; defaults to the active editor.
    path: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct RenameArgs {
    path: Option<String>,
    /// 1-based line of the symbol.
    line: usize,
    /// 1-based column inside the symbol.
    column: usize,
    new_name: String,
}

#[derive(Deserialize, JsonSchema)]
struct WaitArgs {
    /// File whose diagnostics to wait for; defaults to the active editor.
    path: Option<String>,
    /// How long to wait for a fresh report (default 5000).
    timeout_ms: Option<u64>,
}

/// What a tool asks a language server.
pub(super) struct Query {
    pub index: usize,
    pub request: Request,
    pub params: Value,
    pub finish: fn(&mut Ide, LspEvent) -> Result<Value, ToolError>,
}

/// Protocol position of a 1-based position in the document of tab `index`.
pub(super) fn protocol_position(ide: &Ide, index: usize, line: usize, column: usize) -> Result<(String, LspPosition), ToolError> {
    let document = ide.editors.document(index).ok_or_else(|| ToolError::failed("no such tab"))?;
    let path = document.path.clone().ok_or_else(|| ToolError::failed("the buffer has no file name"))?;
    let offset = Position { line, column }.to_offset(document.rope());
    Ok((path, LspPosition::from_offset(document.rope(), offset)))
}

/// Sends `query` once the language server is ready and waits for its answer.
pub(super) fn ask(ide: &mut Ide, query: Query) -> Result<Outcome<Ide>, ToolError> {
    let language = ide.editors.document(query.index).and_then(|document| document.language.clone());
    let language = language.ok_or_else(|| ToolError::failed("this file has no language server"))?;
    let deadline = ide.services.clock.now_ms() + START_TIMEOUT_MS;
    let mut sent: Option<(String, u64)> = None;

    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
        if let Some(key) = &sent {
            return ide.lsp.tool_results.remove(key).map(|event| (query.finish)(ide, event));
        }

        if ide.lsp.is_ready(&language) {
            sent = ide.lsp_request(query.index, query.request, query.params.clone(), true);
            let over = ide.services.clock.now_ms() > deadline || ide.editors.document(query.index).is_none();
            return (sent.is_none() && over).then(|| Err(ToolError::failed("the language server is still loading the project")));
        }

        let starting = ide.lsp.status().iter().any(|(name, _)| *name == ide.lsp.host_of(&language));
        let expired = ide.services.clock.now_ms() > deadline;
        (!starting || expired).then(|| Err(ToolError::failed(format!("no {language} language server is running (is it installed?)"))))
    })))
}

pub(super) fn failure(event: &LspEvent) -> ToolError {
    match event {
        LspEvent::Failed { message, .. } => ToolError::failed(message),
        _ => ToolError::failed("unexpected answer from the language server"),
    }
}

fn locations_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Locations { locations, .. } => Ok(json!(locations.iter().map(|location| ide.location_of(location)).collect::<Vec<_>>())),
        other => Err(failure(&other)),
    }
}

fn hover_result(_: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Hover { text, .. } => Ok(json!(text)),
        other => Err(failure(&other)),
    }
}

fn completions_result(_: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Completions { items, .. } => {
            let rows: Vec<Value> = items
                .iter()
                .take(MAX_COMPLETIONS)
                .map(|item| json!({ "label": item.label, "kind": item.kind, "detail": item.detail, "insert_text": item.insert_text }))
                .collect();
            Ok(json!(rows))
        }
        other => Err(failure(&other)),
    }
}

fn symbols_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Symbols { symbols, .. } => {
            let rows: Vec<Value> = symbols.iter().map(|symbol| json!({ "name": symbol.name, "kind": symbol.kind, "detail": symbol.detail, "depth": symbol.depth, "location": ide.location_of(&symbol.location) })).collect();
            Ok(json!(rows))
        }
        other => Err(failure(&other)),
    }
}

fn edits_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    let LspEvent::Edits { files, .. } = event else {
        return Err(failure(&event));
    };
    let mut changed = Vec::new();

    for file in files.iter().filter(|file| !file.edits.is_empty()) {
        let edits = ide.apply_file_edits(file).map_err(super::fail)?;
        changed.push(json!({ "path": file.path, "edits": edits }));
    }

    Ok(json!({ "files": changed, "note": "buffers are modified but not saved; call text.save_all" }))
}

fn positional(registry: &mut Registry<Ide>, spec: ToolSpec, request: Request, finish: fn(&mut Ide, LspEvent) -> Result<Value, ToolError>) {
    registry.add_outcome(spec, move |ide: &mut Ide, args: PositionArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (path, position) = protocol_position(ide, index, args.line, args.column)?;
        let params = match request {
            Request::References => aide_lsp::references(&path, position),
            _ => aide_lsp::text_document_position(&path, position),
        };
        ask(ide, Query { index, request, params, finish })
    });
}

fn register_tools(registry: &mut Registry<Ide>) {
    let status = ToolSpec::new(
        "lsp.status",
        Level::Read,
        "Running language servers, whether each finished starting, whether they are paused because the instance was not used, and their recent log lines.",
    );
    registry.add(status, |ide: &mut Ide, _: NoArgs| {
        let servers: Vec<Value> = ide.lsp.status().into_iter().map(|(language, ready)| json!({ "language": language, "ready": ready })).collect();
        Ok(json!({ "servers": servers, "paused": ide.lsp.rest.resting, "log": ide.lsp.log.iter().rev().take(20).rev().collect::<Vec<_>>() }))
    });
    positional(registry, ToolSpec::new("nav.definition", Level::Read, "Where the symbol at a position is defined."), Request::Definition, locations_result);
    positional(
        registry,
        ToolSpec::new("nav.references", Level::Read, "Every usage of the symbol at a position, declaration included."),
        Request::References,
        locations_result,
    );
    positional(registry, ToolSpec::new("lsp.hover", Level::Read, "Type and documentation of the symbol at a position."), Request::Hover, hover_result);
    positional(
        registry,
        ToolSpec::new("lsp.completions", Level::Read, "Completion proposals at a position (first 50)."),
        Request::Completion,
        completions_result,
    );
    let symbols = ToolSpec::new("nav.document_symbols", Level::Read, "Outline of a file: functions, types and fields with their positions.");
    registry.add_outcome(symbols, |ide: &mut Ide, args: FileArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (path, _) = protocol_position(ide, index, 1, 1)?;
        ask(ide, Query { index, request: Request::Symbols, params: json!({ "textDocument": aide_lsp::text_document(&path) }), finish: symbols_result })
    });
    let format = ToolSpec::new("format.document", Level::Edit, "Reformats a file with the language server's formatter (buffer only; not saved).");
    registry.add_outcome(format, |ide: &mut Ide, args: FileArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (path, _) = protocol_position(ide, index, 1, 1)?;
        let settings = ide.editors.document(index).map(|document| document.settings.clone()).unwrap_or_default();
        let params = aide_lsp::formatting(&path, settings.indent_width, settings.indent_style == aide_workspace::IndentStyle::Spaces);
        ask(ide, Query { index, request: Request::Formatting, params, finish: edits_result })
    });
    let rename = ToolSpec::new("refactor.rename", Level::Edit, "Renames the symbol at a position in every file that uses it (buffers only; not saved).");
    registry.add_outcome(rename, |ide: &mut Ide, args: RenameArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (path, position) = protocol_position(ide, index, args.line, args.column)?;
        ask(ide, Query { index, request: Request::Rename, params: aide_lsp::rename(&path, position, &args.new_name), finish: edits_result })
    });
    let wait =
        ToolSpec::new("diagnostics.wait", Level::Read, "Waits for the language server to report on a file after an edit, then returns that file's problems.");
    registry.add_outcome(wait, |ide: &mut Ide, args: WaitArgs| wait_for_diagnostics(ide, &args));
}

fn call_rows(ide: &Ide, items: &[CallItem]) -> Value {
    let place = |item: &CallItem| ide.location_of(&LspLocation { path: item.path.clone(), range: item.range });
    json!(items.iter().map(|item| json!({ "name": item.name, "kind": item.kind, "location": place(item) })).collect::<Vec<_>>())
}

fn calls_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Calls { items, .. } => Ok(call_rows(ide, &items)),
        other => Err(failure(&other)),
    }
}

fn traits_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    implemented_result(ide, event, Relation::Supertypes)
}

fn implementors_result(ide: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    implemented_result(ide, event, Relation::Subtypes)
}

fn implemented_result(ide: &Ide, event: LspEvent, relation: Relation) -> Result<Value, ToolError> {
    match event {
        LspEvent::Locations { locations, .. } => Ok(call_rows(ide, &ide.implemented(&locations, relation))),
        other => Err(failure(&other)),
    }
}

/// The function or type at the position, as the server wants it back;
/// null when it has no such hierarchy.
fn prepared_result(_: &mut Ide, event: LspEvent) -> Result<Value, ToolError> {
    match event {
        LspEvent::Calls { items, .. } => {
            items.first().map(aide_lsp::call_item).ok_or_else(|| ToolError::failed("there is nothing of the kind at that position"))
        }
        LspEvent::Failed { pending, unsupported: true, .. } if pending.request == Request::PrepareTypes => Ok(Value::Null),
        other => Err(failure(&other)),
    }
}

/// Asks two things in turn: what is there, then for what is below it in
/// the hierarchy.
fn ask_hierarchy(ide: &mut Ide, args: &PositionArgs, relation: Relation) -> Result<Outcome<Ide>, ToolError> {
    let index = tab_for(ide, args.path.as_deref())?;
    let (path, position) = protocol_position(ide, index, args.line, args.column)?;
    let params = aide_lsp::text_document_position(&path, position);
    let place = params.clone();
    let mut asking = ask(ide, Query { index, request: relation.prepare(), params, finish: prepared_result })?;
    let mut prepared = false;

    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| loop {
        let answer = match &mut asking {
            Outcome::Wait(waiter) => waiter(ide)?,
            Outcome::Done(value) => Ok(value.clone()),
        };
        let params = match answer {
            Ok(params) if !prepared => params,
            answer => return Some(answer),
        };
        prepared = true;
        let query = match (params.is_null(), relation) {
            (false, _) => Query { index, request: relation.level(), params, finish: calls_result },
            (true, Relation::Supertypes) => Query { index, request: Request::Implemented, params: place.clone(), finish: traits_result },
            (true, _) => Query { index, request: Request::Implemented, params: place.clone(), finish: implementors_result },
        };

        match ask(ide, query) {
            Ok(next) => asking = next,
            Err(error) => return Some(Err(error)),
        }
    })))
}

fn register_navigation(registry: &mut Registry<Ide>) {
    let implementations = "The implementations of the interface, trait or method at a position.";
    positional(registry, ToolSpec::new("nav.implementations", Level::Read, implementations), Request::Implementation, locations_result);
    let types = "Where the type of the variable or expression at a position is defined.";
    positional(registry, ToolSpec::new("nav.type_definition", Level::Read, types), Request::TypeDefinition, locations_result);

    for (name, relation, what) in [
        ("nav.callers", Relation::Callers, "The functions that call the one at a position; `location` is the first call in each."),
        ("nav.callees", Relation::Callees, "The functions that the one at a position calls, and where they are defined."),
        ("nav.supertypes", Relation::Supertypes, "What the type at a position builds on: base types, interfaces, or the traits a Rust type implements."),
        ("nav.subtypes", Relation::Subtypes, "What builds on the type at a position: derived types, or the implementors of an interface or trait."),
    ] {
        registry.add_outcome(ToolSpec::new(name, Level::Read, what), move |ide: &mut Ide, args: PositionArgs| ask_hierarchy(ide, &args, relation));
    }
}

fn wait_for_diagnostics(ide: &mut Ide, args: &WaitArgs) -> Result<Outcome<Ide>, ToolError> {
    let index = tab_for(ide, args.path.as_deref())?;
    let (path, _) = protocol_position(ide, index, 1, 1)?;
    ide.lsp_sync();
    let generation = ide.lsp.diagnostics_generation;
    let deadline = ide.services.clock.now_ms() + args.timeout_ms.unwrap_or(5_000);

    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let fresh = ide.lsp.diagnostics_generation != generation && ide.lsp.diagnostics.contains_key(&path);
        let expired = ide.services.clock.now_ms() > deadline;
        (fresh || expired).then(|| Ok(json!({ "fresh": fresh, "problems": ide.problems_in(&path) })))
    })))
}
