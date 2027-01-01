//! Commands of the Project tree's context menu. Each acts on the selected
//! row, so they also work from the keyboard and from Find Action.

use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::services::Pick;
use aide_tools::{Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_ui::{DockSide, Point};

type Action = fn(&mut Ide) -> Result<(), String>;

const SHOW: &str = if cfg!(windows) {
    "Project: Show in Explorer"
} else if cfg!(target_os = "macos") {
    "Project: Reveal in Finder"
} else {
    "Project: Show in File Manager"
};

const COMMANDS: [(&str, &str, Action); 12] = [
    ("project.new_file", "Project: New File...", |ide| ide.prompt_tree(PopupMode::NewFile)),
    ("project.new_folder", "Project: New Folder...", |ide| ide.prompt_tree(PopupMode::NewFolder)),
    ("project.rename", "Project: Rename...", |ide| ide.prompt_tree(PopupMode::RenamePath)),
    ("project.delete", "Project: Delete...", |ide| ide.prompt_tree(PopupMode::DeletePath)),
    ("project.delete_permanently", "Project: Delete Permanently...", |ide| ide.prompt_tree(PopupMode::DeleteForever)),
    ("project.find_in_folder", "Project: Find in Folder...", find_in_folder),
    ("project.copy", "Project: Copy", |ide| ide.copy_in_tree().map(|path| ide.set_status(format!("Copied {path}")))),
    ("project.paste", "Project: Paste...", |ide| ide.paste_in_tree()),
    ("project.copy_path", "Project: Copy Path", |ide| ide.copy_tree_path(false).map(|path| ide.set_status(format!("Copied {path}")))),
    ("project.copy_relative_path", "Project: Copy Relative Path", |ide| ide.copy_tree_path(true).map(|path| ide.set_status(format!("Copied {path}")))),
    ("project.open_in_terminal", "Project: Open in Terminal", open_in_terminal),
    ("project.show_in_folder", SHOW, |ide| ide.show_selected_in_folder()),
];

pub fn register(registry: &mut Registry<Ide>) {
    for (name, title, action) in COMMANDS {
        let description = format!("{title} for the row selected in the Project tree (the project folder when none is).");
        registry.add(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| {
            action(ide).map_err(ToolError::failed)?;
            ide.request_redraw();
            Ok(())
        });
    }

    register_open(registry);
    register_trust(registry);
    let to_folder = "Moves a file or folder of the project into another folder of it, as dragging it there does. #include lines that name it are corrected.";
    registry.add(ToolSpec::new("project.move", Level::Edit, to_folder), |ide: &mut Ide, args: MoveArgs| {
        ide.move_to_folder(&args.path, &args.folder).map_err(ToolError::failed)
    });
    let menu = ToolSpec::new("project.context_menu", Level::Edit, "Opens the context menu of the row selected in the Project tree.")
        .command("Project: Show Context Menu");
    registry.add(menu, |ide: &mut Ide, _: NoArgs| {
        let panel = ide.geometry.dock.panel(DockSide::Left).unwrap_or_default();
        let selected = ide.tree.selected.clone();
        ide.open_tree_menu(Point::new(panel.x + 60.0, panel.y + 60.0), selected);
        Ok(())
    });
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct MoveArgs {
    /// What to move.
    path: String,
    /// The folder it goes to.
    folder: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct OpenArgs {
    /// Path of the folder.
    path: String,
}

/// Opening projects: by path, from a popup, and listing recent ones.
fn register_open(registry: &mut Registry<Ide>) {
    let open = "Opens a folder as a project: in this window when it has no project yet, otherwise in a new AIDE window of its own.";
    registry.add(ToolSpec::new("project.open", Level::Execute, open), |ide: &mut Ide, args: OpenArgs| ide.open_project(&args.path).map_err(ToolError::failed));
    let dialog = "Shows the operating system's folder dialog; the chosen folder opens as a project (see project.open). Returns at once.";
    registry.add(ToolSpec::new("project.open_dialog", Level::Execute, dialog).command("Open Project..."), |ide: &mut Ide, _: NoArgs| {
        ide.choose(Pick::Folder).map_err(ToolError::failed)
    });
    let file = "Shows the operating system's file dialog; the chosen file, from any folder, opens in an editor tab of this window. Returns at once.";
    registry.add(ToolSpec::new("file.open_dialog", Level::Execute, file).command("Open File..."), |ide: &mut Ide, _: NoArgs| {
        ide.choose(Pick::File).map_err(ToolError::failed)
    });
    let menu = "Opens the Open dialog (the button beside the project name): buttons for the system's folder and file dialogs, a path to type \
                (a folder opens as a project, a file in a tab) and the recent projects. See form.state for what it shows.";
    registry.add(ToolSpec::new("project.open_menu", Level::Edit, menu).command("Open..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_open_form();
        Ok(())
    });
    let choose = "Shows recent projects and folders matching a typed path; Tab completes a folder, Enter opens it in a window of its own.";
    registry.add(ToolSpec::new("project.open_recent", Level::Read, choose).command("Open Recent Project..."), |ide: &mut Ide, _: NoArgs| {
        crate::commands::open_popup(ide, PopupMode::OpenProject);
        Ok(())
    });
    let recent = "Lists the folders opened as projects lately, the latest first.";
    registry.add(ToolSpec::new("project.recent", Level::Read, recent), |ide: &mut Ide, _: NoArgs| Ok(ide.recent_projects()));
}

/// Whether the programs of the folder may run.
fn register_trust(registry: &mut Registry<Ide>) {
    let ask = "Asks the user whether the open folder can be trusted. Until then AIDE starts nothing from it: no language server, Git, build, linter, terminal or agent.";
    registry.add(ToolSpec::new("project.trust_dialog", Level::Edit, ask).command("Trust This Folder..."), |ide: &mut Ide, _: NoArgs| {
        ide.ask_trust();
        Ok(())
    });
    let trust = "Trusts a folder and everything in it, without asking the user.";
    registry.add(ToolSpec::new("project.trust", Level::System, trust), |ide: &mut Ide, args: OpenArgs| {
        ide.trust_folder(&aide_workspace::normalize_path(&args.path)).map_err(ToolError::failed)
    });
    let distrust = "Stops trusting the open folder: nothing more is started from it.";
    registry.add(ToolSpec::new("project.distrust", Level::Execute, distrust).command("Stop Trusting This Folder"), |ide: &mut Ide, _: NoArgs| {
        ide.distrust_folder().map_err(ToolError::failed)
    });
}

fn find_in_folder(ide: &mut Ide) -> Result<(), String> {
    let folder = ide.tree_folder()?;
    ide.open_find_in_files(Some(folder));
    Ok(())
}

/// Opens a terminal in the selected folder.
fn open_in_terminal(ide: &mut Ide) -> Result<(), String> {
    let folder = ide.tree_folder()?;
    ide.new_shell_tab(Some(folder))
}
