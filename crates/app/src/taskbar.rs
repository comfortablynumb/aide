//! The projects in the menu of the app's taskbar button (the Jump List
//! on Windows, the menu of the Dock icon on macOS): those open in a running instance, then the recent ones.
//! Every windowed instance writes itself into `instances.json` of the
//! user folder; a project that is already open is brought to the front
//! instead of being opened a second time.

use crate::ide::Ide;
use crate::services::{Services, System};
use aide_workspace::FileSystem;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const FILE: &str = "instances.json";
/// How many recent projects the menu lists after the open ones.
const RECENT_LISTED: usize = 10;
/// A window in front for so long was looked at, even if no key was
/// pressed in it. One that only hands over to another is gone sooner.
const LOOKED_AT_MS: u64 = 2000;

/// A running instance and the project it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub pid: u32,
    pub root: String,
    /// When its window came to the front to be worked in, in
    /// milliseconds since the Unix epoch.
    #[serde(default)]
    pub used: u64,
}

/// What the menu of the taskbar button lists: folders of projects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectLists {
    pub open: Vec<String>,
    pub recent: Vec<String>,
}

/// Gives the projects to list at the moment it is asked.
pub type ProjectSource = Arc<dyn Fn() -> ProjectLists + Send + Sync>;
/// Gives the process of the instance to show in place of this one.
pub type LastUsed = Arc<dyn Fn() -> Option<u32> + Send + Sync>;

/// What tells which instances run: the file they write themselves
/// into, and the system, which knows whether each still has a window.
#[derive(Clone)]
pub struct Registry {
    fs: Arc<dyn FileSystem>,
    system: Arc<dyn System>,
    user_dir: Option<String>,
}

impl Registry {
    pub fn of(services: &Services) -> Self {
        Self { fs: services.fs.clone(), system: services.system.clone(), user_dir: services.user_dir.clone() }
    }

    fn file(&self) -> Option<String> {
        self.user_dir.as_ref().map(|dir| format!("{dir}/{FILE}"))
    }

    /// The instances of the file, in the order they started in.
    fn stored(&self) -> Vec<Instance> {
        let text = self.file().and_then(|file| self.fs.read_to_string(&file).ok());
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// The instances of the file that still have a window.
    fn running(&self) -> Vec<Instance> {
        self.stored().into_iter().filter(|instance| self.system.has_window(instance.pid)).collect()
    }

    /// Notes that the instance `pid` was worked with at `used`.
    fn mark_used(&self, pid: u32, used: u64) {
        let mut instances = self.stored();

        if let Some(instance) = instances.iter_mut().find(|instance| instance.pid == pid && instance.used < used) {
            instance.used = used;
            self.write(&instances);
        }
    }

    /// The instance that was worked with last, when a click on the icon
    /// of the app called this one only because it started first.
    fn last_used(&self) -> Option<u32> {
        let (running, own) = (self.running(), self.system.pid());
        let first = running.first().is_some_and(|instance| instance.pid == own);
        let last = running.iter().max_by_key(|instance| instance.used)?;
        (first && last.pid != own).then_some(last.pid)
    }

    /// The running instances other than this one.
    fn others(&self) -> Vec<Instance> {
        let own = self.system.pid();
        self.running().into_iter().filter(|instance| instance.pid != own).collect()
    }

    fn write(&self, instances: &[Instance]) {
        let Some((file, dir)) = self.file().zip(self.user_dir.clone()) else {
            return;
        };
        let json = serde_json::to_string_pretty(instances).unwrap_or_default();
        let _ = self.fs.create_dir_all(&dir).and_then(|()| self.fs.write(&file, json.as_bytes()));
    }

    /// The projects of `instances`, then the recent ones not among them.
    fn lists_of(&self, instances: Vec<Instance>) -> ProjectLists {
        let mut open: Vec<String> = Vec::new();

        for instance in instances {
            if !open.contains(&instance.root) {
                open.push(instance.root);
            }
        }

        let recent = crate::projects::read_recent(self.fs.as_ref(), self.user_dir.as_deref());
        let recent = recent.into_iter().filter(|path| !open.contains(path)).take(RECENT_LISTED).collect();
        ProjectLists { open, recent }
    }

    /// What to list right now, as the file and the windows have it.
    pub fn lists(&self) -> ProjectLists {
        self.lists_of(self.running())
    }
}

/// The folder as projects are known by: absolute, without a last slash.
pub(crate) fn project_root(services: &Services, folder: &str) -> String {
    services.fs.absolute(folder.trim().trim_end_matches(['/', '\\']))
}

/// Brings the window of the instance that already shows `folder` to the
/// front; `true` when there is one, and nothing is left to start.
pub fn hand_over(services: &Services, folder: &str) -> bool {
    let root = project_root(services, folder);
    let registry = Registry::of(services);
    let showing = registry.others().into_iter().find(|instance| instance.root == root);
    let shown = showing.filter(|instance| services.system.show_window(instance.pid));

    if let Some(instance) = &shown {
        registry.mark_used(instance.pid, services.clock.now_ms());
    }

    shown.is_some()
}

impl Ide {
    /// Starts listing projects on the taskbar, where the system has such
    /// a list; called for an instance with a window of its own.
    pub fn enable_taskbar(&mut self) {
        self.os.taskbar = self.services.system.lists_projects();

        if self.os.taskbar {
            let registry = Registry::of(&self.services);
            let icon = registry.clone();
            self.services.system.watch_projects(Arc::new(move || registry.lists()));
            self.services.system.watch_icon(Arc::new(move || icon.last_used()));
        }

        self.join_taskbar();
    }

    /// Writes this instance with its project among the running ones and
    /// lists the projects again.
    pub(crate) fn join_taskbar(&mut self) {
        let (pid, used) = (self.services.system.pid(), self.services.clock.now_ms());
        let own = self.workspace.as_ref().map(|workspace| Instance { pid, root: workspace.root.clone(), used });
        self.list_instances(own);
    }

    /// Takes this instance out of the running ones: its window closes.
    pub fn leave_taskbar(&mut self) {
        self.list_instances(None);
        self.os.taskbar = false;
    }

    /// The window came to the front or left it. In front for a while, it
    /// was looked at.
    pub(crate) fn focused_instance(&mut self, focused: bool) {
        let now = self.services.clock.now_ms();

        if focused {
            self.os.focused_ms = Some(now);
        } else if self.os.focused_ms.is_some_and(|since| now.saturating_sub(since) >= LOOKED_AT_MS) {
            self.used_instance();
        } else {
            self.os.focused_ms = None;
        }
    }

    /// This instance is worked with: the first key or click after its
    /// window came to the front notes when that was.
    pub(crate) fn used_instance(&mut self) {
        if let Some(since) = self.os.focused_ms.take().filter(|_| self.os.taskbar) {
            Registry::of(&self.services).mark_used(self.services.system.pid(), since);
        }
    }

    fn list_instances(&self, own: Option<Instance>) {
        if !self.os.taskbar {
            return;
        }

        let registry = Registry::of(&self.services);
        let mut instances = registry.others();
        // Another project in this window keeps the place it has.
        let pid = self.services.system.pid();
        let place = registry.stored().iter().take_while(|instance| instance.pid != pid).filter(|instance| instances.contains(instance)).count();
        instances.splice(place..place, own);
        registry.write(&instances);
        self.services.system.list_projects(&registry.lists_of(instances));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use aide_text::Clock;
    use aide_workspace::MemoryFs;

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
    fn a_click_on_the_icon_shows_the_instance_worked_with_last() {
        let stored = r#"[{"pid": 7, "root": "/w/two", "used": 5}]"#;
        let (mut ide, system) = ide(MemoryFs::new().with_file("/w/one/a.rs", ""));
        ide.open_folder("/w/one").unwrap();
        ide.enable_taskbar();
        system.windows.lock().unwrap().extend([1, 7]);
        let icon = system.icon.lock().unwrap().clone().unwrap();
        assert_eq!(icon(), None, "there is no other");
        // Another instance started after this one, and was used later.
        let registry = Registry::of(&ide.services);
        let own = registry.stored()[0].used;
        let with_other = |used: u64| [registry.stored()[..1].to_vec(), vec![Instance { pid: 7, root: "/w/two".into(), used }]].concat();
        registry.write(&with_other(own + 100));
        assert_eq!(icon(), Some(7));
        registry.mark_used(1, own + 200);
        assert_eq!(icon(), None, "this one was used last");
        registry.mark_used(1, own);
        assert_eq!(icon(), None, "an older use changes nothing");
        // This one is not the first: its icon is its own.
        ide.services.fs.write("/user/instances.json", stored.as_bytes()).unwrap();
        ide.join_taskbar();
        registry.mark_used(7, u64::MAX);
        assert_eq!(icon(), None);
    }

    #[test]
    fn a_window_that_only_comes_to_the_front_was_not_used() {
        let clock = Arc::new(crate::services::ManualClock::default());
        let system = Arc::new(TestSystem::default());
        let mut services = test_services(MemoryFs::new().with_file("/w/one/a.rs", ""));
        (services.system, services.clock) = (system.clone(), clock.clone());
        clock.advance_ms(1000);
        let mut ide = Ide::new(services);
        ide.open_folder("/w/one").unwrap();
        ide.enable_taskbar();
        let start = clock.now_ms();
        let used = |ide: &Ide| Registry::of(&ide.services).stored()[0].used;
        let focus = |ide: &mut Ide, focused: bool| ide.handle_input(aide_ui::InputEvent::Focus(focused));
        clock.advance_ms(5000);
        focus(&mut ide, true);
        clock.advance_ms(100);
        focus(&mut ide, false);
        assert_eq!(used(&ide), start, "it only handed over to another");
        focus(&mut ide, true);
        clock.advance_ms(50);
        ide.handle_input(aide_ui::InputEvent::Scroll { position: aide_ui::Point::new(1.0, 1.0), dx: 0.0, dy: 1.0 });
        assert_eq!(used(&ide), start + 5100, "from when it came to the front");
        clock.advance_ms(10_000);
        focus(&mut ide, true);
        clock.advance_ms(LOOKED_AT_MS);
        focus(&mut ide, false);
        assert_eq!(used(&ide), start + 15_150, "it was looked at");
    }

    #[test]
    fn a_menu_built_when_it_is_asked_for_sees_what_changed_since() {
        let (mut ide, system) = ide(MemoryFs::new().with_file("/w/one/a.rs", "").with_file("/user/recent.json", r#"["/w/old"]"#));
        ide.open_folder("/w/one").unwrap();
        ide.enable_taskbar();
        let source = system.watched.lock().unwrap().clone().unwrap();
        system.windows.lock().unwrap().extend([1, 9]);
        assert_eq!(source(), ProjectLists { open: vec!["/w/one".into()], recent: vec!["/w/old".into()] });
        // Another instance starts and writes itself into the file.
        let both = r#"[{"pid": 1, "root": "/w/one"}, {"pid": 9, "root": "/w/old"}]"#;
        ide.services.fs.write("/user/instances.json", both.as_bytes()).unwrap();
        assert_eq!(source(), ProjectLists { open: vec!["/w/one".into(), "/w/old".into()], recent: Vec::new() });
    }

    #[test]
    fn a_system_without_such_a_list_gets_nothing() {
        let (mut ide, system) = ide(MemoryFs::new().with_file("/w/one/a.rs", ""));
        *system.no_project_list.lock().unwrap() = true;
        ide.open_folder("/w/one").unwrap();
        ide.enable_taskbar();
        assert!(system.listed.lock().unwrap().is_none() && system.watched.lock().unwrap().is_none());
        assert!(ide.services.fs.read_to_string("/user/instances.json").is_err());
    }
}
