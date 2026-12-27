use super::fail;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("file", "Save and close the files open in editor tabs.");
    let save = ToolSpec::new(
        "file.save",
        Level::Edit,
        "Saves the active editor to disk, reformatting it first when `format_on_save` is set and a language server runs.",
    )
    .command("Save");
    registry.add(save, |ide: &mut Ide, _: NoArgs| {
        let index = ide.editors.active.ok_or_else(|| ToolError::failed("no file is open"))?;

        // A file without a name is asked for one.
        if ide.editors.document(index).is_some_and(|document| document.path.is_none()) {
            ide.choose_save_path();
            return Ok(());
        }

        ide.save_formatted(index).map_err(fail)
    });
    let save_all = ToolSpec::new("file.save_all", Level::Edit, "Saves every modified editor to disk.").command("Save All");
    registry.add(save_all, |ide: &mut Ide, _: NoArgs| save_all_tabs(ide));
    register_close_many(registry);
    let close = ToolSpec::new("file.close", Level::Edit, "Closes the active editor tab; with unsaved changes a dialog asks first.").command("Close Tab");
    registry.add(close, |ide: &mut Ide, _: NoArgs| {
        if let Some(index) = ide.editors.active {
            ide.ask_close_tab(index);
        }

        Ok(())
    });
    register_new(registry);
}

#[derive(Deserialize, JsonSchema)]
struct SaveAsArgs {
    /// Where to write the file (absolute, or relative to the project).
    path: String,
}

fn register_new(registry: &mut Registry<Ide>) {
    let new = "Opens an empty file without a name; saving it asks where to put it (or use `file.save_to`).";
    registry.add(ToolSpec::new("file.new", Level::Edit, new).command("New File"), |ide: &mut Ide, _: NoArgs| {
        ide.new_untitled();
        Ok(())
    });
    let ask = "Asks where to save the active file with the system's dialog (interactive).";
    registry.add(ToolSpec::new("file.save_as", Level::Edit, ask).command("Save As..."), |ide: &mut Ide, _: NoArgs| {
        ide.editors.active.ok_or_else(|| ToolError::failed("no file is open"))?;
        ide.choose_save_path();
        Ok(())
    });
    let save_to = "Writes the active file to `path`, which its tab then shows; the file it came from is left as it is on disk.";
    registry.add(ToolSpec::new("file.save_to", Level::Edit, save_to), |ide: &mut Ide, args: SaveAsArgs| {
        let path = super::workspace::resolve_path(ide, &args.path);
        ide.save_as(&path).map_err(ToolError::failed)
    });
}

/// Closing several tabs, counted from the active one; tabs with unsaved
/// changes stay open.
fn register_close_many(registry: &mut Registry<Ide>) {
    use crate::close::CloseTabs;
    let commands = [
        ("file.close_others", "Close Other Tabs", CloseTabs::Others),
        ("file.close_all", "Close All Tabs", CloseTabs::All),
        ("file.close_left", "Close Tabs to the Left", CloseTabs::Left),
        ("file.close_right", "Close Tabs to the Right", CloseTabs::Right),
        ("file.close_unmodified", "Close Unmodified Tabs", CloseTabs::Unmodified),
    ];

    for (name, title, which) in commands {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}, relative to the active tab. Tabs with unsaved changes stay open.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            let message = ide.close_tabs(which).map_err(ToolError::failed)?;
            ide.set_status(message.clone());
            Ok(message)
        });
    }

    let copy = ToolSpec::new("file.copy_path", Level::Edit, "Copies the path of the active file to the clipboard.").command("Copy Path of Active File");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| ide.copy_active_path().map_err(ToolError::failed));
    let show = ToolSpec::new("file.show_in_folder", Level::Edit, "Shows the active file in the system's file manager.").command(crate::reveal::TITLE);
    registry.add(show, |ide: &mut Ide, _: NoArgs| ide.show_active_in_folder().map_err(ToolError::failed));
}

/// Saves all dirty tabs and returns how many were written.
pub(crate) fn save_all_tabs(ide: &mut Ide) -> Result<usize, ToolError> {
    let dirty: Vec<usize> =
        (0..ide.editors.tabs.len()).filter(|index| ide.editors.document(*index).is_some_and(|doc| doc.buffer().is_dirty() && doc.path.is_some())).collect();

    for index in &dirty {
        ide.save_tab(*index).map_err(fail)?;
    }

    Ok(dirty.len())
}
