//! The projects in the menu of the app's taskbar button (the Jump List
//! on Windows): those open in a running instance, then the recent ones.
//! Every windowed instance writes itself into `instances.json` of the
//! user folder; a project that is already open is brought to the front
//! instead of being opened a second time.

use crate::ide::Ide;
use crate::services::Services;
use serde::{Deserialize, Serialize};

const FILE: &str = "instances.json";
/// How many recent projects the menu lists after the open ones.
const RECENT_LISTED: usize = 10;

/// A running instance and the project it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub pid: u32,
    pub root: String,
}

/// What the menu of the taskbar button lists: folders of projects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectLists {
    pub open: Vec<String>,
    pub recent: Vec<String>,
}

fn file(services: &Services) -> Option<String> {
    services.user_dir.as_ref().map(|dir| format!("{dir}/{FILE}"))
}

/// The other instances of the file that still have a window.
fn other_instances(services: &Services) -> Vec<Instance> {
    let stored = file(services).and_then(|file| services.fs.read_to_string(&file).ok());
    let listed: Vec<Instance> = stored.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let own = services.system.pid();
    listed.into_iter().filter(|instance| instance.pid != own && services.system.has_window(instance.pid)).collect()
}

fn write_instances(services: &Services, instances: &[Instance]) {
    let Some((file, dir)) = file(services).zip(services.user_dir.clone()) else {
        return;
    };
    let json = serde_json::to_string_pretty(instances).unwrap_or_default();
    let _ = services.fs.create_dir_all(&dir).and_then(|()| services.fs.write(&file, json.as_bytes()));
}

/// The folder as projects are known by: absolute, without a last slash.
pub(crate) fn project_root(services: &Services, folder: &str) -> String {
    services.fs.absolute(folder.trim().trim_end_matches(['/', '\\']))
}

/// Brings the window of the instance that already shows `folder` to the
/// front; `true` when there is one, and nothing is left to start.
pub fn hand_over(services: &Services, folder: &str) -> bool {
    let root = project_root(services, folder);
    let showing = other_instances(services).into_iter().find(|instance| instance.root == root);
    showing.is_some_and(|instance| services.system.show_window(instance.pid))
}

impl Ide {
    /// Starts listing projects on the taskbar, where the system has such
    /// a list; called for an instance with a window of its own.
    pub fn enable_taskbar(&mut self) {
        self.os.taskbar = self.services.system.lists_projects();
        self.join_taskbar();
    }

    /// Writes this instance with its project among the running ones and
    /// lists the projects again.
    pub(crate) fn join_taskbar(&mut self) {
        let own = self.workspace.as_ref().map(|workspace| Instance { pid: self.services.system.pid(), root: workspace.root.clone() });
        self.list_instances(own);
    }

    /// Takes this instance out of the running ones: its window closes.
    pub fn leave_taskbar(&mut self) {
        self.list_instances(None);
        self.os.taskbar = false;
    }

    fn list_instances(&self, own: Option<Instance>) {
        if !self.os.taskbar {
            return;
        }

        let instances: Vec<Instance> = other_instances(&self.services).into_iter().chain(own).collect();
        write_instances(&self.services, &instances);
        let mut open: Vec<String> = Vec::new();

        for instance in instances {
            if !open.contains(&instance.root) {
                open.push(instance.root);
            }
        }

        let recent = self.recent_projects().into_iter().filter(|path| !open.contains(path)).take(RECENT_LISTED).collect();
        self.services.system.list_projects(&ProjectLists { open, recent });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide(fs: MemoryFs) -> (Ide, Arc<TestSystem>) {
        let system = Arc::new(TestSystem::default());
        let mut services = test_services(fs);
        services.system = system.clone();
        (Ide::new(services), system)
    }

    fn instances(ide: &Ide) -> Vec<(u32, String)> {
        let text = ide.services.fs.read_to_string("/user/instances.json").unwrap();
        serde_json::from_str::<Vec<Instance>>(&text).unwrap().into_iter().map(|instance| (instance.pid, instance.root)).collect()
    }

    #[test]
    fn the_taskbar_lists_open_projects_and_then_recent_ones() {
        let stored = r#"[{"pid": 7, "root": "/w/two"}, {"pid": 8, "root": "/w/gone"}]"#;
        let fs =
            MemoryFs::new().with_file("/w/one/a.rs", "").with_file("/user/instances.json", stored).with_file("/user/recent.json", r#"["/w/two", "/w/old"]"#);
        let (mut ide, system) = ide(fs);
        system.windows.lock().unwrap().push(7);
        ide.open_folder("/w/one").unwrap();
        assert!(system.listed.lock().unwrap().is_none(), "nothing is listed for an instance without a window");

        ide.enable_taskbar();
        assert_eq!(instances(&ide), [(7, "/w/two".to_string()), (1, "/w/one".to_string())], "the instance whose window is gone is dropped");
        let lists = system.listed.lock().unwrap().clone().unwrap();
        assert_eq!((lists.open, lists.recent), (vec!["/w/two".to_string(), "/w/one".to_string()], vec!["/w/old".to_string()]));

        ide.leave_taskbar();
        assert_eq!(instances(&ide), [(7, "/w/two".to_string())]);
        let lists = system.listed.lock().unwrap().clone().unwrap();
        assert_eq!((lists.open, lists.recent), (vec!["/w/two".to_string()], vec!["/w/one".to_string(), "/w/old".to_string()]));
    }

    #[test]
    fn a_project_opened_later_joins_the_list() {
        let (mut ide, system) = ide(MemoryFs::new().with_file("/w/one/a.rs", ""));
        ide.enable_taskbar();
        assert_eq!(system.listed.lock().unwrap().clone().unwrap(), ProjectLists::default());
        ide.open_project("/w/one/").unwrap();
        assert_eq!(system.listed.lock().unwrap().clone().unwrap().open, ["/w/one"]);
    }

    #[test]
    fn a_project_that_is_open_is_brought_to_the_front_instead_of_opened_again() {
        let stored = r#"[{"pid": 7, "root": "/w/two"}, {"pid": 8, "root": "/w/one"}]"#;
        let (ide, system) = ide(MemoryFs::new().with_file("/w/one/a.rs", "").with_file("/w/two/b.rs", "").with_file("/user/instances.json", stored));
        system.windows.lock().unwrap().push(7);
        assert!(hand_over(&ide.services, "/w/two/"));
        assert_eq!(*system.shown.lock().unwrap(), [7]);
        assert!(!hand_over(&ide.services, "/w/one"), "its instance has no window any more");
        assert!(!hand_over(&ide.services, "/w/three"));
    }

    #[test]
    fn a_system_without_such_a_list_gets_nothing() {
        let (mut ide, system) = ide(MemoryFs::new().with_file("/w/one/a.rs", ""));
        *system.no_project_list.lock().unwrap() = true;
        ide.open_folder("/w/one").unwrap();
        ide.enable_taskbar();
        assert!(system.listed.lock().unwrap().is_none() && ide.services.fs.read_to_string("/user/instances.json").is_err());
    }
}
