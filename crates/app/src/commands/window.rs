use crate::ide::{Focus, Ide};
use aide_tools::{Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_workspace::FileKind;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("window", "Tabs, focus and tool window visibility.");
    registry.toolset("project", "Keyboard navigation of the Project tool window.");
    add(registry, "window.next_tab", "Select Next Tab", |ide| cycle_tab(ide, 1));
    add(registry, "window.previous_tab", "Select Previous Tab", |ide| cycle_tab(ide, -1));
    add(registry, "window.move_tab_left", "Move Tab Left", |ide| ide.shift_tab(-1));
    add(registry, "window.move_tab_right", "Move Tab Right", |ide| ide.shift_tab(1));
    let pin = "Pins the active tab (it goes first, and stays open when many tabs are closed at once), or lets go of it. Returns whether it is pinned.";
    registry.add(ToolSpec::new("window.toggle_pin", Level::Edit, pin).command("Pin or Unpin Tab"), |ide: &mut Ide, _: NoArgs| {
        ide.editors.active.and_then(|active| ide.toggle_pin(active)).ok_or_else(|| ToolError::failed("no file is open"))
    });
    add(registry, "window.focus_editor", "Focus Editor", |ide| ide.focus = Focus::Editor);
    add(registry, "window.split_right", "Split Right", Ide::split_right);
    add(registry, "window.unsplit", "Unsplit", Ide::unsplit);
    add(registry, "window.focus_other_split", "Go to Other Split", Ide::focus_other_pane);
    add(registry, "window.distraction_free", "Toggle Distraction Free Mode", |ide| ide.dock.toggle_distraction_free());
    add(registry, "window.toggle_undocked", "Tool Window: Toggle Undocked Mode", |ide| toggle_side_mode(ide, |area| &mut area.overlay));
    add(registry, "window.toggle_auto_hide", "Tool Window: Toggle Auto-Hide", |ide| toggle_side_mode(ide, |area| &mut area.auto_hide));
    add(registry, "window.toggle_bottom", "Toggle Bottom Tool Windows", toggle_bottom);
    add(registry, "window.maximize_bottom", "Tool Window: Maximize or Restore the Bottom Tool Window", maximize_bottom);
    add(registry, "window.toggle_project", "Toggle Project Tool Window", |ide| toggle_tool_window(ide, "project"));
    add(registry, "window.show_project", "Select in Project Tree", show_project);
    add(registry, "settings.preferences", "Preferences...", Ide::open_preferences);
    registry.toolset("help", "Newer versions of AIDE.");
    add(registry, "help.check_updates", "Check for Updates", Ide::check_for_updates);
    add(registry, "help.open_release", "Open the Release Page", Ide::open_release);
    add(registry, "help.copy_install_command", "Copy the Install Command", Ide::copy_install_command);
    add(registry, "help.skip_update", "Skip This Update", Ide::skip_update);
    add(registry, "help.update_menu", "Update Actions", Ide::open_update_menu);
    add(registry, "window.quit", "Exit", Ide::request_exit);
    add(registry, "editor.context_menu", "Editor: Context Menu", Ide::open_menu_at_caret);
    add(registry, "project.up", "Project: Select Previous", |ide| move_tree(ide, -1));
    add(registry, "project.down", "Project: Select Next", |ide| move_tree(ide, 1));
    let activate = ToolSpec::new("project.activate", Level::Edit, "Opens the selected file or toggles the selected folder in the Project tree.")
        .command("Project: Open Selected");
    registry.add(activate, |ide: &mut Ide, _: NoArgs| {
        let selected = ide.tree.selected.clone().ok_or_else(|| ToolError::failed("nothing is selected in the Project tree"))?;
        activate_tree_path(ide, &selected)
    });
}

/// Shows the Project tree with the keyboard on the active file's row.
fn show_project(ide: &mut Ide) {
    ide.dock.show("project");
    ide.focus = Focus::Tree;
}

fn add(registry: &mut Registry<Ide>, name: &str, title: &str, run: fn(&mut Ide)) {
    let description = format!("{title} (window command).");
    registry.add(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| {
        run(ide);
        ide.request_redraw();
        Ok(())
    });
}

fn cycle_tab(ide: &mut Ide, delta: isize) {
    let count = ide.editors.tabs.len() as isize;

    if let (Some(active), true) = (ide.editors.active, count > 0) {
        ide.editors.activate((active as isize + delta).rem_euclid(count) as usize);
        ide.focus = Focus::Editor;
    }
}

/// Shows or hides a tool window and moves focus accordingly.
/// Flips a mode of the dock side whose tool window has the keyboard (the
/// bottom side when the editor has it).
fn toggle_side_mode(ide: &mut Ide, flag: fn(&mut aide_ui::DockArea) -> &mut bool) {
    let side = match &ide.focus {
        Focus::Tree => ide.dock.side_of("project"),
        Focus::Panel(id) => ide.dock.side_of(id),
        _ => None,
    };
    let side = side.unwrap_or(aide_ui::DockSide::Bottom);
    let flag = flag(ide.dock.area_mut(side));
    *flag = !*flag;
    let state = if *flag { "on" } else { "off" };
    ide.set_status(format!("{side:?} tool windows: mode {state}"));
    ide.request_redraw();
}

/// Opens the bottom panel on the window it showed last (the first one
/// before any was shown), or closes it.
fn toggle_bottom(ide: &mut Ide) {
    let area = ide.dock.area(aide_ui::DockSide::Bottom);
    let window = area.active.clone().or_else(|| area.windows.first().cloned());

    if let Some(window) = window {
        toggle_tool_window(ide, &window);
    }
}

/// Makes the bottom tool window as tall as the window allows, or
/// gives it back the height it had; one that is hidden is shown.
fn maximize_bottom(ide: &mut Ide) {
    if ide.dock.area(aide_ui::DockSide::Bottom).visible().is_none() {
        toggle_bottom(ide);
    }

    let maximized = ide.dock.toggle_maximized();
    ide.set_status(if maximized { "Bottom tool window maximized" } else { "Bottom tool window restored" });
}

pub(crate) fn toggle_tool_window(ide: &mut Ide, id: &str) {
    ide.dock.toggle(id);
    ide.focus = match (ide.dock.is_visible(id), id) {
        (true, "project") => Focus::Tree,
        (true, other) => Focus::Panel(other.to_string()),
        (false, _) => ide.main_focus(),
    };

    if id == "terminal" {
        ide.ensure_shell();
    }

    // The tests come before the output.
    ide.run.tests.view.has_keys = id == "run";
    ide.request_redraw();
}

fn move_tree(ide: &mut Ide, delta: isize) {
    if let Some(workspace) = &ide.workspace {
        ide.tree.move_selection(&workspace.index, delta);
    }
}

/// Opens a file or toggles a folder, as a click or Enter in the tree does.
pub(crate) fn activate_tree_path(ide: &mut Ide, path: &str) -> Result<(), ToolError> {
    ide.tree.selected = Some(path.to_string());
    ide.request_redraw();
    let is_dir = ide.services.fs.stat(path).map(|stat| stat.kind == FileKind::Directory).unwrap_or(false);

    if is_dir {
        ide.tree.toggle(path);
        return Ok(());
    }

    ide.open_file(path).map(|_| ()).map_err(super::fail)
}

#[cfg(test)]
mod resize_tests {
    use crate::ide::Ide;
    use crate::services::test_services;
    use crate::target::Target;
    use aide_ui::{DockSide, InputEvent, Modifiers, MouseButton, Point};
    use aide_workspace::MemoryFs;

    fn down(position: Point, clicks: u8) -> InputEvent {
        InputEvent::MouseDown { position, button: MouseButton::Left, clicks, modifiers: Modifiers::NONE }
    }

    #[test]
    fn the_bottom_tool_window_is_dragged_taller_and_maximized() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "fn a() {}\n")));
        ide.open_folder("/w").unwrap();
        ide.run_command("window.toggle_bottom", serde_json::Value::Null).unwrap();
        ide.paint();
        let panel = ide.geometry.dock.bottom.unwrap();
        let edge = Point::new(panel.x + 200.0, panel.y + 1.0);
        assert_eq!(ide.scene.hit_test(edge).map(|hit| hit.target.clone()), Some(Target::Splitter(DockSide::Bottom)), "the edge is above the header");
        ide.handle_input(InputEvent::MouseMove { position: edge });
        assert_eq!(ide.pointer_shape(), aide_gfx::Pointer::ResizeRows);
        ide.handle_input(down(edge, 1));
        ide.handle_input(InputEvent::MouseMove { position: Point::new(edge.x, panel.y - 120.0) });
        ide.handle_input(InputEvent::MouseUp { position: Point::new(edge.x, panel.y - 120.0), button: MouseButton::Left });
        ide.paint();
        let taller = ide.geometry.dock.bottom.unwrap();
        assert_eq!((taller.h - panel.h).round(), 120.0, "the edge follows the mouse");
        assert_eq!(ide.pointer_shape(), aide_gfx::Pointer::ResizeRows, "the edge is where the mouse let go of it");
        ide.handle_input(InputEvent::MouseMove { position: Point::new(edge.x, taller.y + 60.0) });
        assert_eq!(ide.pointer_shape(), aide_gfx::Pointer::Arrow);

        ide.handle_input(down(Point::new(edge.x, taller.y + 1.0), 2));
        ide.paint();
        let whole = ide.geometry.dock.bottom.unwrap();
        assert!(ide.dock.area(DockSide::Bottom).maximized && whole.h > taller.h && ide.geometry.dock.center.h < 40.0);
        assert!(ide.scene.nodes.iter().any(|node| node.label == "Restore the height of the tool window"));
        ide.run_command("window.maximize_bottom", serde_json::Value::Null).unwrap();
        ide.paint();
        assert_eq!(ide.geometry.dock.bottom.unwrap().h, taller.h, "its own height is back");
    }
}
