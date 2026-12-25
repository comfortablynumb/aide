//! Going back and forward, recent files, closed tabs and zooming.

use super::open_popup;
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::term_session::TermPlace;
use aide_tools::{Level, NoArgs, Registry, ToolError, ToolSpec};

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("view", "The size of the code in the window.");

    for (name, title, forward) in [("nav.back", "Go Back", false), ("nav.forward", "Go Forward", true)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: moves between the places the caret jumped from. Returns whether there was one."));
        registry.add(spec.command(title), move |ide: &mut Ide, _: NoArgs| Ok(ide.go_in_history(forward)));
    }

    let edit = "Moves the caret to where the text was changed last; from there, to the change before, through all files.";
    registry.add(ToolSpec::new("nav.last_edit", Level::Edit, edit).command("Go to Last Edit Location"), |ide: &mut Ide, _: NoArgs| {
        ide.go_to_last_edit().map_err(ToolError::failed)
    });

    for (name, title, forward) in [("nav.next_problem", "Go to Next Problem", true), ("nav.previous_problem", "Go to Previous Problem", false)] {
        let what = format!("{title}: an error or warning, through all files; the filter of the Problems window counts. Returns the problem.");
        registry
            .add(ToolSpec::new(name, Level::Edit, what).command(title), move |ide: &mut Ide, _: NoArgs| ide.go_to_problem(forward).map_err(ToolError::failed));
    }

    let recent = ToolSpec::new("nav.recent_files", Level::Edit, "Lists the files used last to choose one (interactive).").command("Recent Files...");
    registry.add(recent, |ide: &mut Ide, _: NoArgs| {
        open_popup(ide, PopupMode::RecentFiles);
        Ok(())
    });
    let reopen = ToolSpec::new("file.reopen_closed", Level::Edit, "Opens the tab closed last again and returns its path.").command("Reopen Closed Tab");
    registry.add(reopen, |ide: &mut Ide, _: NoArgs| ide.reopen_closed_tab().map_err(ToolError::failed));

    register_bookmarks(registry);

    for (name, title, steps) in [("view.zoom_in", "Zoom In", Some(1.0)), ("view.zoom_out", "Zoom Out", Some(-1.0)), ("view.zoom_reset", "Reset Zoom", None)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: the size of the code in this window; the settings stay as they are.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            ide.zoom(steps);
            Ok(())
        });
    }

    let copy = ToolSpec::new("agent.copy_selection", Level::Edit, "Copies the text selected in the agent's terminal.").command("Agent: Copy Selection");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| ide.copy_term(TermPlace::Agent).map_err(ToolError::failed));
    let paste = ToolSpec::new("agent.paste", Level::Edit, "Pastes the clipboard into the agent's terminal.").command("Agent: Paste");
    registry.add(paste, |ide: &mut Ide, _: NoArgs| {
        let text = ide.services.clipboard.get().unwrap_or_default();
        ide.paste_term(TermPlace::Agent, &text).map_err(ToolError::failed)
    });
}

fn register_bookmarks(registry: &mut Registry<Ide>) {
    let toggle = "Marks the line of the caret to come back to it, or takes the mark away. Returns whether the line is marked now.";
    registry.add(ToolSpec::new("nav.toggle_bookmark", Level::Edit, toggle).command("Toggle Bookmark"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_bookmark().map_err(ToolError::failed)
    });

    for (name, title, forward) in [("nav.next_bookmark", "Next Bookmark", true), ("nav.previous_bookmark", "Previous Bookmark", false)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: goes to it, through all files of the project.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| ide.go_to_bookmark(forward).map_err(ToolError::failed));
    }

    let show = ToolSpec::new("nav.show_bookmarks", Level::Edit, "Lists the bookmarks to choose one (interactive).").command("Show Bookmarks...");
    registry.add(show, |ide: &mut Ide, _: NoArgs| {
        open_popup(ide, PopupMode::Bookmarks);
        Ok(())
    });
    let list = "The bookmarks of the project: file and line.";
    registry.add(ToolSpec::new("nav.bookmarks", Level::Read, list), |ide: &mut Ide, _: NoArgs| {
        Ok(ide.history.bookmarks.all().into_iter().map(|(path, line)| serde_json::json!({ "path": path, "line": line })).collect::<Vec<_>>())
    });
}
