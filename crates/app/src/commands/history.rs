//! Going back and forward, recent files, closed tabs and zooming.

use super::open_popup;
use crate::ide::Ide;
use crate::popup::PopupMode;
use aide_tools::{Level, NoArgs, Registry, ToolError, ToolSpec};

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("view", "The size of the code in the window.");

    for (name, title, forward) in [("nav.back", "Go Back", false), ("nav.forward", "Go Forward", true)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: moves between the places the caret jumped from. Returns whether there was one."));
        registry.add(spec.command(title), move |ide: &mut Ide, _: NoArgs| Ok(ide.go_in_history(forward)));
    }

    let recent = ToolSpec::new("nav.recent_files", Level::Edit, "Lists the files used last to choose one (interactive).").command("Recent Files...");
    registry.add(recent, |ide: &mut Ide, _: NoArgs| {
        open_popup(ide, PopupMode::RecentFiles);
        Ok(())
    });
    let reopen = ToolSpec::new("file.reopen_closed", Level::Edit, "Opens the tab closed last again and returns its path.").command("Reopen Closed Tab");
    registry.add(reopen, |ide: &mut Ide, _: NoArgs| ide.reopen_closed_tab().map_err(ToolError::failed));

    for (name, title, steps) in [("view.zoom_in", "Zoom In", Some(1.0)), ("view.zoom_out", "Zoom Out", Some(-1.0)), ("view.zoom_reset", "Reset Zoom", None)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: the size of the code in this window; the settings stay as they are.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            ide.zoom(steps);
            Ok(())
        });
    }

    let copy = ToolSpec::new("agent.copy_selection", Level::Edit, "Copies the text selected in the agent's terminal.").command("Agent: Copy Selection");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| ide.copy_agent_terminal().map_err(ToolError::failed));
    let paste = ToolSpec::new("agent.paste", Level::Edit, "Pastes the clipboard into the agent's terminal.").command("Agent: Paste");
    registry.add(paste, |ide: &mut Ide, _: NoArgs| {
        let text = ide.services.clipboard.get().unwrap_or_default();
        ide.agent_terminal_paste(&text).map_err(ToolError::failed)
    });
}
