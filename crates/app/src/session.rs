//! Window layout and open tabs are remembered per project in
//! `.aide/session.json` and restored when the folder is opened again.

use crate::ide::{Focus, Ide};
use aide_ui::{DockLayout, DockSide};
use aide_workspace::relative_to;
use serde::{Deserialize, Serialize};

const FILE: &str = ".aide/session.json";

/// Tool windows and the side each starts on.
const TOOL_WINDOWS: [(&str, DockSide); 7] = [
    ("project", DockSide::Left),
    ("run", DockSide::Bottom),
    ("problems", DockSide::Bottom),
    ("usages", DockSide::Bottom),
    ("debug", DockSide::Bottom),
    ("git", DockSide::Bottom),
    ("terminal", DockSide::Bottom),
];

/// Docks every tool window that `dock` does not know yet.
pub(crate) fn register_tool_windows(dock: &mut DockLayout) {
    for (id, side) in TOOL_WINDOWS {
        dock.register(id, side);
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    dock: DockLayout,
    /// Open files, relative to the project folder, in tab order.
    #[serde(default)]
    files: Vec<String>,
    /// Those of them that are pinned.
    #[serde(default)]
    pinned: Vec<String>,
    #[serde(default)]
    active: Option<String>,
    /// Marked lines, by file relative to the project folder.
    #[serde(default)]
    bookmarks: crate::bookmarks::Bookmarks,
    /// How C and C++ projects are built.
    #[serde(default)]
    build: aide_runner::Variant,
    #[serde(default)]
    sanitize: bool,
}

impl Ide {
    fn session_json(&self, root: &str) -> String {
        let inside =
            |index: usize| self.editors.document(index)?.path.as_ref().filter(|path| path.starts_with(root)).map(|path| relative_to(path, root).to_string());
        let tabs = self.editors.document_tabs();
        let pinned = tabs.iter().copied().filter(|index| self.editors.tabs[*index].pinned).filter_map(inside).collect();
        let files = tabs.into_iter().filter_map(inside).collect();
        let bookmarks = self.history.bookmarks.renamed(|path| path.starts_with(root).then(|| relative_to(path, root).to_string()));
        let stored = Stored {
            dock: self.dock.clone(),
            files,
            pinned,
            active: self.editors.active.and_then(inside),
            bookmarks,
            build: self.run.cpp.variant.clone(),
            sanitize: self.run.cpp.sanitize,
        };
        serde_json::to_string_pretty(&stored).unwrap_or_default()
    }

    /// Writes the layout and open tabs of the open folder.
    pub(crate) fn save_session(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|workspace| workspace.root.clone()) else {
            return;
        };
        let json = self.session_json(&root);
        let fs = &self.services.fs;
        let written = fs.create_dir_all(&format!("{root}/.aide")).and_then(|_| fs.write(&format!("{root}/{FILE}"), json.as_bytes()));

        if let Err(error) = written {
            self.set_status(format!("The window layout was not saved: {error}"));
        }
    }

    /// Restores what [`Ide::save_session`] wrote; files that are gone are
    /// skipped.
    pub(crate) fn load_session(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|workspace| workspace.root.clone()) else {
            return;
        };
        let stored = self.services.fs.read_to_string(&format!("{root}/{FILE}")).ok();
        let Some(stored) = stored.and_then(|text| serde_json::from_str::<Stored>(&text).ok()) else {
            return;
        };
        self.dock = stored.dock;
        (self.run.cpp.variant, self.run.cpp.sanitize) = (stored.build, stored.sanitize);
        self.history.bookmarks = stored.bookmarks.renamed(|path| Some(format!("{root}/{path}")));
        // The debugger's console is a view of the Debug tool window now.
        self.dock.unregister("console");
        // The agent has the first tab of the editor area.
        self.dock.unregister("agent");
        register_tool_windows(&mut self.dock);

        for file in stored.files.iter().chain(&stored.active) {
            let opened = self.open_file(&format!("{root}/{file}"));

            if let Some(index) = opened.ok().filter(|_| stored.pinned.contains(file)) {
                self.editors.set_pinned(index, true);
            }
        }

        self.history.clear_places();
    }
}

impl Ide {
    /// Layer a dock side is painted on: undocked sides float over the editor.
    pub(crate) fn side_layer(&self, side: DockSide) -> aide_ui::Layer {
        if self.dock.area(side).overlay {
            aide_ui::Layer::Floating
        } else {
            aide_ui::Layer::Base
        }
    }

    /// Closes auto-hide tool windows when the keyboard returns to the editor.
    pub(crate) fn apply_auto_hide(&mut self) {
        if self.focus == self.input.last_focus {
            return;
        }

        if self.focus == Focus::Editor && self.dock.hide_auto_hidden() {
            self.request_redraw();
        }

        self.input.last_focus = self.focus.clone();
    }
}

#[cfg(test)]
mod tests {
    use crate::ide::Ide;
    use crate::services::test_services;
    use aide_ui::DockSide;
    use aide_workspace::MemoryFs;

    #[test]
    fn layout_and_tabs_come_back_when_the_folder_is_reopened() {
        let fs = MemoryFs::new().with_file("/w/a.c", "a").with_file("/w/b.c", "b").with_file("/w/c.c", "c");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.c").unwrap();
        ide.open_file("/w/b.c").unwrap();
        ide.open_file("/w/c.c").unwrap();
        ide.open_file("/w/b.c").unwrap();
        ide.dock.hide("project");
        ide.dock.show("problems");
        ide.dock.resize(DockSide::Bottom, 310.0);
        ide.save_session();
        ide.services.fs.remove("/w/c.c").unwrap();
        ide.editors = Default::default();
        ide.dock = Default::default();
        ide.open_folder("/w").unwrap();
        let titles: Vec<String> = (0..ide.editors.tabs.len()).map(|index| ide.editors.title(index)).collect();
        assert_eq!(titles, ["a.c", "b.c"]);
        assert_eq!(ide.editors.active, Some(1));
        assert!(!ide.dock.is_visible("project") && ide.dock.is_visible("problems"));
        assert_eq!(ide.dock.area(DockSide::Bottom).size, 310.0);
        assert!(ide.dock.side_of("terminal").is_some());
    }

    #[test]
    fn auto_hide_windows_close_when_the_editor_gets_the_keyboard() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "a")));
        ide.open_folder("/w").unwrap();
        ide.show_panel("run");
        ide.run_command("window.toggle_auto_hide", serde_json::Value::Null).unwrap();
        ide.run_command("window.toggle_undocked", serde_json::Value::Null).unwrap();
        ide.tick();
        assert!(ide.dock.is_visible("run") && ide.side_layer(DockSide::Bottom) == aide_ui::Layer::Floating);
        ide.run_command("window.focus_editor", serde_json::Value::Null).unwrap();
        ide.tick();
        assert!(!ide.dock.is_visible("run"));
        assert!(ide.dock.is_visible("project"), "docked windows stay");
    }
}
