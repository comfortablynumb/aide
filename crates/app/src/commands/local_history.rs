//! Commands of the local history: earlier versions of a file.

use super::{fail, resolve_path};
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolSpec};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct FileArgs {
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct VersionArgs {
    path: String,
    /// `stored` of a version from `history.list`.
    stored: String,
}

/// The version named in `args`, provided it is one of that file.
fn known(ide: &Ide, args: &VersionArgs) -> Result<String, String> {
    let path = resolve_path(ide, &args.path);
    ide.versions_of(&path).iter().any(|version| version.stored == args.stored).then_some(path).ok_or_else(|| "that file has no such version".to_string())
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("history", "Local history: the texts a file had before it was saved or changed by something else, kept without git.");
    let show = "Lists the earlier versions of the active file; the chosen one is shown beside the file as it is now.";
    registry.add(ToolSpec::new("history.show", Level::Edit, show).command("Local History..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_local_history(None).map_err(fail)
    });
    let selected = "Lists the earlier versions of the file selected in the Project tree.";
    registry.add(ToolSpec::new("project.local_history", Level::Edit, selected).command("Project: Local History of Selected..."), |ide: &mut Ide, _: NoArgs| {
        let path = ide.tree_selection().map_err(fail)?;
        ide.open_local_history(Some(path)).map_err(fail)
    });
    let restore = "Gives the file the text of the earlier version on the Compare page; Undo takes it back.";
    registry.add(
        ToolSpec::new("history.restore_compared", Level::Edit, restore).command("Local History: Restore the Version Shown"),
        |ide: &mut Ide, _: NoArgs| ide.restore_compared().map_err(fail),
    );
    let list = "The earlier versions of a file, the newest first: until when it had that text, and what changed it then.";
    registry.add(ToolSpec::new("history.list", Level::Read, list), |ide: &mut Ide, args: FileArgs| Ok(ide.versions_of(&resolve_path(ide, &args.path))));
    let read = "The text of an earlier version of a file.";
    registry.add(ToolSpec::new("history.read", Level::Read, read), |ide: &mut Ide, args: VersionArgs| {
        known(ide, &args).map_err(fail)?;
        ide.read_file(&args.stored).map(|(text, _)| text).map_err(fail)
    });
    let bring = "Opens the file with the text of an earlier version, as one edit that is not saved.";
    registry.add(ToolSpec::new("history.restore", Level::Edit, bring), |ide: &mut Ide, args: VersionArgs| {
        let path = known(ide, &args).map_err(fail)?;
        ide.restore_version(&path, &args.stored).map_err(fail)
    });
}
