//! Commands of the Compare page.

use super::workspace::resolve_path;
use crate::compare::Side;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::{Deserialize, Serialize};

type Action = fn(&mut Ide) -> Result<(), String>;
type PageAction = fn(&mut Ide);

const COMMANDS: [(&str, &str, Action); 4] = [
    ("compare.ask", "Compare With...", |ide| ide.ask_compare(None)),
    ("compare.choose_file", "Compare With Another File...", Ide::choose_compare_file),
    ("compare.with_saved", "Compare With Saved", Ide::compare_with_saved),
    ("compare.with_clipboard", "Compare With Clipboard", Ide::compare_with_clipboard),
];

/// What the page itself offers.
const PAGE: [(&str, &str, PageAction); 6] = [
    ("compare.next", "Compare: Next Change", |ide| ide.go_to_compared_change(true)),
    ("compare.previous", "Compare: Previous Change", |ide| ide.go_to_compared_change(false)),
    ("compare.swap", "Compare: Swap Sides", Ide::swap_compared),
    ("compare.toggle_changes_only", "Compare: Show Changes Only", Ide::toggle_changes_only),
    ("compare.focus", "Compare: Show the Page", Ide::show_compare),
    ("compare.close", "Compare: Close", Ide::close_compare),
];

#[derive(Deserialize, JsonSchema)]
struct FilesArgs {
    /// The file shown on the left (absolute, or relative to the project).
    left: String,
    /// The file shown on the right.
    right: String,
}

#[derive(Serialize)]
struct Shown {
    left: String,
    right: String,
    changes: usize,
    added: usize,
    removed: usize,
    /// Every line with `+`, `-` or a space before it, or a note.
    text: String,
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("compare", "Two files side by side: what differs between them.");

    for (name, title, run) in COMMANDS {
        let description = format!("{title} (the active file is the right side).");
        registry.add(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| run(ide).map_err(ToolError::failed));
    }

    for (name, title, run) in PAGE {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}, on the page with two texts side by side.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            run(ide);
            Ok(())
        });
    }

    let files = "Shows two files side by side; `compare.result` then tells what differs.";
    registry.add(ToolSpec::new("compare.files", Level::Edit, files), |ide: &mut Ide, args: FilesArgs| {
        let (left, right) = (resolve_path(ide, &args.left), resolve_path(ide, &args.right));
        ide.compare(Side::File(left), Side::File(right));
        Ok(())
    });
    let result =
        "What the Compare page shows: the two sides, how many changes there are, and the lines (only the changes and those around them when that is chosen).";
    registry.add(ToolSpec::new("compare.result", Level::Read, result), |ide: &mut Ide, _: NoArgs| {
        let compared = ide.editors.compare.compared.as_ref().ok_or_else(|| ToolError::failed("nothing is being compared"))?;
        let found = &compared.found;
        let (left, right) = (compared.left.title(), compared.right.title());
        Ok(Shown { left, right, changes: found.changes.len(), added: found.added, removed: found.removed, text: found.as_text() })
    });
    let from_tree = "Asks which file to compare the one selected in the Project tree with (interactive).";
    registry.add(ToolSpec::new("project.compare", Level::Edit, from_tree).command("Project: Compare Selected With..."), |ide: &mut Ide, _: NoArgs| {
        let selected = ide.tree_selection().map_err(ToolError::failed)?;
        ide.ask_compare(Some(selected)).map_err(ToolError::failed)
    });
}
