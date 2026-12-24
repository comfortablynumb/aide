//! C: header and source files, declarations and definitions.

use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::run::Location;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
struct PlaceArgs {
    /// The file of the function; the active one by default.
    path: Option<String>,
    /// A 1-based line of the function; the one of the caret by default.
    line: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct PairArgs {
    /// The name without an ending, e.g. `parser` or `net/socket`.
    name: String,
}

/// Puts the caret where the arguments say.
fn go_to(ide: &mut Ide, args: &PlaceArgs) -> Result<(), ToolError> {
    let path = match &args.path {
        Some(path) => super::resolve_path(ide, path),
        None => ide.editors.active_document().and_then(|document| document.path.clone()).ok_or_else(|| ToolError::failed("no file is open"))?,
    };
    let Some(line) = args.line else {
        return ide.open_file(&path).map(|_| ()).map_err(super::fail);
    };
    ide.open_location(&Location { path, line, column: 1 }).map_err(super::fail)
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("c", "C code: header and source files, and the declaration or definition a function lacks.");
    let switch = ToolSpec::new("c.switch_header_source", Level::Read, "Goes from a C header to its source file or back, to the same function when it has it.");
    registry.add(switch.command("Switch Between Header and Source"), |ide: &mut Ide, _: NoArgs| {
        ide.switch_header_source().map(|path| json!({ "path": path })).map_err(ToolError::failed)
    });
    let define = "Writes the definition of a declared C function into the source file, after the function that comes before it in the header, and goes to its \
                  body. The text is not saved.";
    registry.add(ToolSpec::new("c.create_definition", Level::Edit, define).command("Create Definition"), |ide: &mut Ide, args: PlaceArgs| {
        go_to(ide, &args)?;
        ide.create_definition().map(|place| json!({ "path": place.path, "line": place.line })).map_err(ToolError::failed)
    });
    let declare = "Declares a defined C function in its header; a static one further up in its own file. The text is not saved.";
    registry.add(
        ToolSpec::new("c.create_declaration", Level::Edit, declare).command("Create Declaration"),
        |ide: &mut Ide, args: PlaceArgs| -> Result<Value, ToolError> {
            go_to(ide, &args)?;
            ide.create_declaration().map(|path| json!({ "path": path })).map_err(ToolError::failed)
        },
    );
    let pair = "Creates a guarded C header and a source file that includes it, in the folder selected in the Project tree.";
    registry.add(ToolSpec::new("c.new_pair", Level::Edit, pair), |ide: &mut Ide, args: PairArgs| {
        ide.create_c_pair(&args.name).map(|(header, source)| json!({ "header": header, "source": source })).map_err(ToolError::failed)
    });
    let ask = "Asks for the name of a new C header and source file, for the folder selected in the Project tree.";
    registry.add(ToolSpec::new("c.new_pair_prompt", Level::Edit, ask).command("New C Header and Source..."), |ide: &mut Ide, _: NoArgs| {
        ide.prompt_tree(PopupMode::NewPair).map_err(ToolError::failed)
    });
}
