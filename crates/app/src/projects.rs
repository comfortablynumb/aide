//! Opening projects: each project has its own AIDE window. The first one
//! opens in this window; any further one starts another instance.

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use crate::services::Pick;
use aide_workspace::normalize_path;
use std::sync::mpsc::{channel, Receiver, Sender};

const RECENT_MAX: usize = 15;
const FOLDER_LIMIT: usize = 40;

type Picked = (Pick, Result<Option<String>, String>);

/// The system file dialog runs off the UI thread; its answer comes back
/// through this channel.
pub struct Picker {
    outbox: Sender<Picked>,
    inbox: Receiver<Picked>,
    /// True while a dialog is on screen.
    pub open: bool,
}

impl Default for Picker {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { outbox, inbox, open: false }
    }
}

/// The recent projects kept in the user folder, the latest first.
pub(crate) fn read_recent(fs: &dyn aide_workspace::FileSystem, user_dir: Option<&str>) -> Vec<String> {
    let stored = user_dir.and_then(|dir| fs.read_to_string(&format!("{dir}/recent.json")).ok());
    stored.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

impl Ide {
    /// Shows the system's dialog for a project folder or a file. The
    /// choice is acted on when the dialog closes.
    pub fn choose(&mut self, what: Pick) -> Result<(), String> {
        if self.os.picker.open {
            return Err("a file dialog is already open".to_string());
        }

        self.os.picker.open = true;
        let (outbox, waker, system) = (self.os.picker.outbox.clone(), self.waker.clone(), self.services.system.clone());
        self.services.background.spawn(Box::new(move || {
            let answer = system.pick(&what);
            let _ = outbox.send((what, answer));
            waker();
        }));
        Ok(())
    }

    /// Acts on what was chosen in the system dialog: a folder opens as a
    /// project, a file in an editor tab of this window.
    pub(crate) fn drain_picks(&mut self) {
        while let Ok((what, answer)) = self.os.picker.inbox.try_recv() {
            self.os.picker.open = false;
            let compare = self.picked_to_compare();
            let done = match (what, answer) {
                (Pick::Save(_), Ok(path)) => self.saved_as(path.as_deref()),
                (Pick::Save(_), Err(message)) => self.saved_as(None).and(Err(message)),
                (_, Ok(None)) => Ok(()),
                (Pick::Folder, Ok(Some(folder))) => self.open_project(&folder).map(|_| ()),
                (Pick::File, Ok(Some(file))) if compare => self.compare_chosen(&file),
                (Pick::File, Ok(Some(file))) => self.open_file(&file).map(|_| ()).map_err(|error| error.to_string()),
                (Pick::Folder, Err(message)) => {
                    // Without a system dialog, the folder is typed instead.
                    crate::commands::open_popup(self, PopupMode::OpenProject);
                    Err(message)
                }
                (Pick::File, Err(message)) => Err(format!("{message}; use Go to File, or start AIDE with the file's path")),
            };

            if let Err(message) = done {
                self.set_status(message);
            }

            self.request_redraw();
        }
    }
}

impl Ide {
    fn recent_file(&self) -> Option<String> {
        self.services.user_dir.as_ref().map(|dir| format!("{dir}/recent.json"))
    }

    /// Folders opened lately, the latest first.
    pub fn recent_projects(&self) -> Vec<String> {
        read_recent(self.services.fs.as_ref(), self.services.user_dir.as_deref())
    }

    /// Puts `root` at the top of the recent projects.
    pub(crate) fn remember_project(&mut self, root: &str) {
        let Some((file, dir)) = self.recent_file().zip(self.services.user_dir.clone()) else {
            return;
        };
        let mut recent = self.recent_projects();
        recent.retain(|other| other != root);
        recent.insert(0, root.to_string());
        recent.truncate(RECENT_MAX);
        let json = serde_json::to_string_pretty(&recent).unwrap_or_default();
        // Not being able to remember a project must not stop it opening.
        let _ = self.services.fs.create_dir_all(&dir).and_then(|_| self.services.fs.write(&file, json.as_bytes()));
        self.os.recent = recent;
    }

    /// Reads the recent projects again while the empty editor area lists
    /// them: other AIDE windows add to them. Called every two seconds.
    pub(crate) fn refresh_recent_projects(&mut self) {
        if !self.editors.tabs.is_empty() {
            return;
        }

        let recent = self.recent_projects();

        if recent != self.os.recent {
            self.os.recent = recent;
            self.request_redraw();
        }
    }

    /// Up to `limit` recent projects other than the one open here, as
    /// last read.
    pub(crate) fn other_recent_projects(&self, limit: usize) -> Vec<String> {
        let current = self.workspace.as_ref().map(|workspace| workspace.root.as_str());
        self.os.recent.iter().filter(|path| Some(path.as_str()) != current).take(limit).cloned().collect()
    }

    /// Opens a recent project that was clicked; what went wrong goes to
    /// the status bar.
    pub(crate) fn open_recent_project(&mut self, folder: &str) {
        if let Err(message) = self.open_project(folder) {
            self.set_status(message);
        }
    }

    /// What a click on a recent project does.
    pub(crate) fn recent_project_tip(&self, folder: &str) -> String {
        let place = if self.workspace.is_some() { "a new window" } else { "this window" };
        format!("{folder}\nClick to open it in {place}")
    }

    /// Folders inside the folder part of `typed` whose name starts with
    /// what follows its last slash.
    fn folders_matching(&self, typed: &str) -> Vec<String> {
        let Some((parent, prefix)) = typed.rsplit_once('/') else {
            return Vec::new();
        };
        let (parent, prefix) = (format!("{parent}/"), prefix.to_lowercase());
        let names = self.services.fs.read_dir(&parent).unwrap_or_default();
        let wanted = |name: &String| name.to_lowercase().starts_with(&prefix) && (prefix.starts_with('.') || !name.starts_with('.'));
        let paths = names.iter().filter(|name| wanted(name)).map(|name| format!("{parent}{name}"));
        paths.filter(|path| self.is_folder(path)).take(FOLDER_LIMIT).collect()
    }

    /// Rows of the Open Project popup: the typed folder itself, folders
    /// completing it, and recent projects that contain the text.
    pub(crate) fn project_items(&self, query: &str) -> Vec<PopupItem> {
        let typed = query.trim().replace('\\', "/");
        let current = self.workspace.as_ref().map(|workspace| workspace.root.clone());
        let needle = typed.to_lowercase();
        let recent = self.recent_projects().into_iter().filter(|path| Some(path) != current.as_ref() && path.to_lowercase().contains(&needle));
        let mut paths: Vec<(String, &str)> = Vec::new();

        if typed.len() > 1 && self.is_folder(&typed) {
            paths.push((normalize_path(&typed), "open this folder"));
        }

        paths.extend(self.folders_matching(&typed).into_iter().map(|path| (path, "folder")));
        paths.extend(recent.map(|path| (path, "recent project")));
        let mut seen = std::collections::HashSet::new();
        paths.retain(|(path, _)| seen.insert(path.clone()));
        paths.into_iter().map(|(path, detail)| PopupItem { label: path.clone(), detail: detail.to_string(), action: PopupAction::OpenProject(path) }).collect()
    }

    /// Tab in the Open Project popup: continues typing inside the
    /// selected folder.
    pub(crate) fn complete_project_path(&mut self) {
        let Some(popup) = &mut self.popup else {
            return;
        };

        if let Some(PopupAction::OpenProject(path)) = popup.chosen().map(|item| item.action.clone()) {
            popup.query = format!("{path}/").into();
            crate::commands::refresh_popup(self);
        }
    }

    /// Opens `folder` as a project: here when this window has none yet,
    /// otherwise in a new AIDE window. Returns what happened.
    pub fn open_project(&mut self, folder: &str) -> Result<String, String> {
        let root = crate::taskbar::project_root(&self.services, folder);

        if !self.is_folder(&root) {
            return Err(format!("{root} is not a folder"));
        }

        let message = match self.workspace.as_ref().map(|workspace| workspace.root == root) {
            Some(true) => format!("{root} is already open in this window"),
            Some(false) => {
                self.services.system.open_instance(&root)?;
                self.remember_project(&root);
                format!("Opened {root} in a new window")
            }
            None => {
                self.open_folder(&root).map_err(|error| error.to_string())?;
                format!("Opened {root}")
            }
        };
        self.set_status(message.clone());
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide() -> (Ide, Arc<TestSystem>) {
        let fs = MemoryFs::new().with_file("/w/one/a.rs", "").with_file("/w/other/b.rs", "").with_file("/w/two/c.rs", "").with_file("/w/notes.txt", "");
        let mut services = test_services(fs);
        let system = Arc::new(TestSystem::default());
        services.system = system.clone();
        (Ide::new(services), system)
    }

    #[test]
    fn the_system_dialog_opens_projects_and_files() {
        let (mut ide, system) = ide();
        let answer = |answer| *system.picked.lock().unwrap() = Some(answer);
        ide.choose(Pick::Folder).unwrap();
        ide.tick();
        assert!(ide.workspace.is_none() && !ide.os.picker.open, "a cancelled dialog changes nothing");
        answer(Ok(Some("/w/one".to_string())));
        ide.choose(Pick::Folder).unwrap();
        ide.tick();
        assert_eq!(ide.workspace.as_ref().unwrap().root, "/w/one");
        answer(Ok(Some("/w/notes.txt".to_string())));
        ide.choose(Pick::File).unwrap();
        ide.tick();
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/notes.txt"), "a file outside the project opens here");
        answer(Err("no file dialog".to_string()));
        ide.choose(Pick::Folder).unwrap();
        ide.tick();
        assert_eq!((ide.popup.as_ref().map(|popup| popup.mode), ide.status.as_str()), (Some(PopupMode::OpenProject), "no file dialog"));
        ide.os.picker.open = true;
        assert!(ide.choose(Pick::File).is_err());
    }

    fn labels(items: Vec<PopupItem>) -> Vec<String> {
        items.into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn the_first_project_opens_here_and_the_next_in_a_new_window() {
        let (mut ide, system) = ide();
        assert_eq!(ide.open_project("/w/one/").unwrap(), "Opened /w/one");
        assert_eq!(ide.workspace.as_ref().unwrap().root, "/w/one");
        assert_eq!(ide.open_project("/w/two").unwrap(), "Opened /w/two in a new window");
        assert_eq!((ide.workspace.as_ref().unwrap().root.as_str(), system.opened.lock().unwrap().clone()), ("/w/one", vec!["/w/two".to_string()]));
        assert!(ide.open_project("/w/one").unwrap().contains("already open"));
        assert!(ide.open_project("/w/notes.txt").unwrap_err().contains("not a folder"));
        assert_eq!(ide.recent_projects(), ["/w/two", "/w/one"]);
    }

    #[test]
    fn the_empty_editor_area_lists_recent_projects_and_a_click_opens_one() {
        let fs =
            MemoryFs::new().with_file("/w/one/a.rs", "").with_file("/w/two/c.rs", "").with_file("/user/recent.json", "[\"/w/two\", \"/w/one\", \"/gone\"]");
        let mut services = test_services(fs);
        let system = Arc::new(TestSystem::default());
        services.system = system.clone();
        let mut ide = Ide::new(services);
        ide.tick();
        assert_eq!(ide.other_recent_projects(8), ["/w/two", "/w/one", "/gone"], "read when the window starts");
        ide.paint();
        let row = |ide: &Ide, folder: &str| ide.scene.hits.iter().any(|hit| hit.target == crate::target::Target::OpenProject(folder.into()));
        assert!(row(&ide, "/w/two") && row(&ide, "/w/one"));
        assert!(ide.recent_project_tip("/w/one").ends_with("this window"));

        ide.open_recent_project("/gone");
        assert_eq!(ide.status, "/gone is not a folder");
        ide.open_recent_project("/w/one");
        assert_eq!(ide.workspace.as_ref().unwrap().root, "/w/one");
        assert_eq!(ide.other_recent_projects(8), ["/w/two", "/gone"], "the project of this window is left out");
        assert_eq!(ide.other_recent_projects(1), ["/w/two"]);
        ide.paint();
        assert!(row(&ide, "/w/two") && !row(&ide, "/w/one"));
        assert!(ide.recent_project_tip("/w/two").ends_with("a new window"));
        ide.open_recent_project("/w/two");
        assert_eq!(*system.opened.lock().unwrap(), ["/w/two"]);
    }

    #[test]
    fn the_popup_offers_recent_projects_and_completes_folders() {
        let (mut ide, _) = ide();
        ide.open_project("/w/one").unwrap();
        ide.open_project("/w/two").unwrap();
        assert_eq!(labels(ide.project_items("")), ["/w/two"], "the project of this window is not offered");
        assert_eq!(labels(ide.project_items("/w/o")), ["/w/one", "/w/other"]);
        assert_eq!(labels(ide.project_items("\\w\\two")), ["/w/two"]);
        assert_eq!(labels(ide.project_items("/w/")), ["/w", "/w/one", "/w/other", "/w/two"]);
        crate::commands::open_popup(&mut ide, PopupMode::OpenProject);
        ide.popup.as_mut().unwrap().query = "/w/ot".into();
        crate::commands::refresh_popup(&mut ide);
        ide.complete_project_path();
        assert_eq!(ide.popup.as_ref().unwrap().query, "/w/other/");
    }
}
