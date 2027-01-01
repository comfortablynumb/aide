use aide_process::ProcessHost;
use aide_text::Clock;
use aide_workspace::{FileSystem, WorkspaceScanner};
use std::sync::Arc;

/// System clipboard access, abstracted so the IDE runs headless and in tests.
pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: &str);
    /// The files and folders that were copied, here or in another program.
    fn files(&mut self) -> Vec<String>;
    /// Puts files and folders on the clipboard in place of a text.
    fn set_files(&mut self, paths: &[String]);
    /// What was copied last, the newest first, as far as it is remembered.
    fn recent(&self) -> Vec<&str> {
        Vec::new()
    }
    /// Forgets what is remembered.
    fn forget(&mut self) {}
}

/// Copied files where a text is pasted: their paths, one on each line.
pub(crate) fn as_text(files: &[String]) -> Option<String> {
    (!files.is_empty()).then(|| files.join("\n"))
}

/// Clipboard that lives in memory (headless mode and tests).
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    text: Option<String>,
    files: Vec<String>,
}

impl Clipboard for MemoryClipboard {
    fn get(&mut self) -> Option<String> {
        self.text.clone().or_else(|| as_text(&self.files))
    }

    fn set(&mut self, text: &str) {
        (self.text, self.files) = (Some(text.to_string()), Vec::new());
    }

    fn files(&mut self) -> Vec<String> {
        self.files.clone()
    }

    fn set_files(&mut self, paths: &[String]) {
        (self.text, self.files) = (None, paths.to_vec());
    }
}

/// Runs work off the UI thread. Tests run it inline to stay deterministic.
pub trait Background: Send + Sync {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>);
}

/// One operating system thread per piece of work.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreadBackground;

impl Background for ThreadBackground {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(work);
    }
}

/// Runs the work immediately on the calling thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct InlineBackground;

impl Background for InlineBackground {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}

/// What the operating system's file dialog is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    Folder,
    File,
    /// Where to save a file; the path suggested first.
    Save(String),
}

/// What only the operating system can tell or do for the app itself.
pub trait System: Send + Sync {
    /// Memory the process uses right now, in bytes; `None` where the
    /// system does not tell.
    fn memory_bytes(&self) -> Option<u64>;
    /// Starts another instance of the app on `folder`.
    fn open_instance(&self, folder: &str) -> Result<(), String>;
    /// Shows the system's dialog for choosing a folder or a file and waits
    /// for the answer: `Ok(None)` when it was cancelled, `Err` when the
    /// system has no such dialog.
    fn pick(&self, what: &Pick) -> Result<Option<String>, String>;
    /// Where the system can end the program without the window closing
    /// (Quit in the menu of macOS): `waker` is called when it wants to
    /// and [`System::set_unsaved`] said that work would be lost.
    fn watch_quit(&self, _waker: Arc<dyn Fn() + Send + Sync>) {}
    /// Whether ending the program now would lose changes.
    fn set_unsaved(&self, _unsaved: bool) {}
    /// True once after the system was kept from ending the program.
    fn quit_asked(&self) -> bool {
        false
    }
    /// Whether [`System::adopt_environment`] has something to wait for.
    fn awaits_environment(&self) -> bool {
        false
    }
    /// Takes the environment of the user's shell, where the system starts
    /// the app without it (the Dock of macOS).
    fn adopt_environment(&self) {}
    /// An environment variable of the process.
    fn env(&self, name: &str) -> Option<String>;
    /// Whether shortcuts are pressed with Command, as on a Mac, where
    /// they are shown as `Cmd+` and `Option+`.
    fn command_key(&self) -> bool {
        false
    }
    /// The installed fonts for code. Slow: not for the UI thread.
    fn code_fonts(&self) -> Vec<aide_ui::FontFile> {
        Vec::new()
    }
    /// Reads an image file. Slow: not for the UI thread.
    fn decode_image(&self, _bytes: &[u8]) -> Result<aide_gfx::DecodedImage, String> {
        Err("images cannot be read here".to_string())
    }
    /// Shows a file or folder in the system's file manager, selected.
    fn show_in_folder(&self, _path: &str) -> Result<(), String> {
        Err("no file manager can be opened here".to_string())
    }
    /// Shows `news` as a notification of the system, in place of the one
    /// before; `opened` is called when the user clicks it.
    fn notify(&self, _news: &crate::news::News, _opened: crate::news::Opened) {}
    /// Takes the notification away: the user is back, or AIDE ends.
    fn withdraw_news(&self) {}
    /// Shows a page in the user's browser.
    fn open_url(&self, _url: &str) -> Result<(), String> {
        Err("no browser can be opened here".to_string())
    }
    /// How programs that are not written in Go are profiled here.
    fn profile_method(&self) -> aide_profile::Method {
        aide_profile::Method::Own
    }
    /// AIDE's own sampler, where programs are profiled with it.
    fn sampler(&self) -> Option<Box<dyn aide_profile::Sampler>> {
        None
    }
    /// The programs running on this computer.
    fn processes(&self) -> Vec<crate::processes::ProcessInfo> {
        Vec::new()
    }
    /// The id of this process.
    fn pid(&self) -> u32 {
        0
    }
    /// Whether a program can be started held, for a debugger to attach to
    /// before it runs (Windows).
    fn holds_programs(&self) -> bool {
        false
    }
    /// Where the system looks for applications.
    fn app_menu(&self) -> crate::menu_entry::AppMenu {
        crate::menu_entry::AppMenu::Desktop
    }
    /// Writes a shortcut to `program` into `file` (Windows).
    fn save_shortcut(&self, _file: &str, _program: &str) -> Result<(), String> {
        Err("there are no shortcuts here".to_string())
    }
    /// Whether the taskbar button of the app has a menu that can list
    /// projects (the Jump List of Windows).
    fn lists_projects(&self) -> bool {
        false
    }
    /// Puts the projects in the menu of the app's taskbar button, where
    /// that menu is written ahead (Windows).
    fn list_projects(&self, _lists: &crate::taskbar::ProjectLists) {}
    /// Where that menu is built each time it opens (the Dock of macOS):
    /// what to ask for the projects then.
    fn watch_projects(&self, _source: crate::taskbar::ProjectSource) {}
    /// For a system where the icon of the app always calls the instance
    /// that started first: what to ask for the one to show instead.
    fn watch_icon(&self, _last_used: crate::taskbar::LastUsed) {}
    /// Whether the process `pid` is an instance of the app with a window.
    fn has_window(&self, _pid: u32) -> bool {
        false
    }
    /// Brings the window of the instance `pid` to the front; `false`
    /// when it has none.
    fn show_window(&self, _pid: u32) -> bool {
        false
    }
}

/// A [`System`] for tests: a settable memory reading, and a record of the
/// instances that were asked for.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestSystem {
    pub memory: std::sync::Mutex<Option<u64>>,
    pub opened: std::sync::Mutex<Vec<String>>,
    pub sampler: Option<fn() -> Box<dyn aide_profile::Sampler>>,
    /// What the file dialog answers next; cancelled when nothing is set.
    pub picked: std::sync::Mutex<Option<Result<Option<String>, String>>>,
    /// Environment variables the tests set.
    pub env: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    /// Whether the system is a Mac, where shortcuts use Command.
    pub command_key: bool,
    /// The projects last put in the menu of the taskbar button.
    pub listed: std::sync::Mutex<Option<crate::taskbar::ProjectLists>>,
    /// What a menu built on demand asks for the projects.
    pub watched: std::sync::Mutex<Option<crate::taskbar::ProjectSource>>,
    /// What a click on the icon asks for the instance to show.
    pub icon: std::sync::Mutex<Option<crate::taskbar::LastUsed>>,
    /// Set for a system whose taskbar lists no projects.
    pub no_project_list: std::sync::Mutex<bool>,
    /// The other instances that have a window, by process id.
    pub windows: std::sync::Mutex<Vec<u32>>,
    /// The fonts that are installed.
    pub fonts: Vec<aide_ui::FontFile>,
    /// The programs that run.
    pub processes: Vec<crate::processes::ProcessInfo>,
    /// Whether programs can be started held.
    pub holds_programs: bool,
    /// Where applications are looked for, when a test minds.
    pub menu: Option<crate::menu_entry::AppMenu>,
    /// The shortcuts written: the file and the program.
    pub shortcuts: std::sync::Mutex<Vec<(String, String)>>,
    /// The instances whose window was brought to the front.
    pub shown: std::sync::Mutex<Vec<u32>>,
    /// The paths shown in the file manager.
    pub revealed: std::sync::Mutex<Vec<String>>,
    /// The notifications shown, and what a click on one calls.
    pub notified: std::sync::Mutex<Vec<(crate::news::News, crate::news::Opened)>>,
    /// How often they were taken away.
    pub withdrawn: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl TestSystem {
    pub fn with_memory(bytes: u64) -> Self {
        Self { memory: std::sync::Mutex::new(Some(bytes)), ..Default::default() }
    }

    /// A Mac: shortcuts use Command.
    pub fn mac() -> Self {
        Self { command_key: true, ..Default::default() }
    }

    pub fn set_memory(&self, bytes: u64) {
        *self.memory.lock().unwrap() = Some(bytes);
    }
}

#[cfg(test)]
impl System for TestSystem {
    fn memory_bytes(&self) -> Option<u64> {
        *self.memory.lock().unwrap()
    }

    fn open_instance(&self, folder: &str) -> Result<(), String> {
        self.opened.lock().unwrap().push(folder.to_string());
        Ok(())
    }

    fn show_in_folder(&self, path: &str) -> Result<(), String> {
        self.revealed.lock().unwrap().push(path.to_string());
        Ok(())
    }

    fn notify(&self, news: &crate::news::News, opened: crate::news::Opened) {
        self.notified.lock().unwrap().push((news.clone(), opened));
    }

    fn withdraw_news(&self) {
        self.withdrawn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn pick(&self, _: &Pick) -> Result<Option<String>, String> {
        self.picked.lock().unwrap().take().unwrap_or(Ok(None))
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env.lock().unwrap().get(name).cloned()
    }

    fn command_key(&self) -> bool {
        self.command_key
    }

    fn holds_programs(&self) -> bool {
        self.holds_programs
    }

    fn app_menu(&self) -> crate::menu_entry::AppMenu {
        self.menu.unwrap_or(crate::menu_entry::AppMenu::Desktop)
    }

    fn save_shortcut(&self, file: &str, program: &str) -> Result<(), String> {
        self.shortcuts.lock().unwrap().push((file.to_string(), program.to_string()));
        Ok(())
    }

    fn code_fonts(&self) -> Vec<aide_ui::FontFile> {
        self.fonts.clone()
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        self.opened.lock().unwrap().push(url.to_string());
        Ok(())
    }

    fn sampler(&self) -> Option<Box<dyn aide_profile::Sampler>> {
        self.sampler.map(|make| make())
    }

    /// The tests write the size of an image in place of the image.
    fn decode_image(&self, bytes: &[u8]) -> Result<aide_gfx::DecodedImage, String> {
        let text = String::from_utf8_lossy(bytes);
        let size = text.split_once('x').and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)));
        let (width, height): (u32, u32) = size.ok_or("no image")?;
        let picture = aide_ui::Picture::new(width, height, vec![9; (width * height * 4) as usize]).ok_or("empty")?;
        Ok(aide_gfx::DecodedImage { picture, width, height, format: "TEST".to_string() })
    }

    fn processes(&self) -> Vec<crate::processes::ProcessInfo> {
        self.processes.clone()
    }

    fn pid(&self) -> u32 {
        1
    }

    fn lists_projects(&self) -> bool {
        !*self.no_project_list.lock().unwrap()
    }

    fn list_projects(&self, lists: &crate::taskbar::ProjectLists) {
        *self.listed.lock().unwrap() = Some(lists.clone());
    }

    fn watch_projects(&self, source: crate::taskbar::ProjectSource) {
        *self.watched.lock().unwrap() = Some(source);
    }

    fn watch_icon(&self, last_used: crate::taskbar::LastUsed) {
        *self.icon.lock().unwrap() = Some(last_used);
    }

    fn has_window(&self, pid: u32) -> bool {
        self.windows.lock().unwrap().contains(&pid)
    }

    fn show_window(&self, pid: u32) -> bool {
        let there = self.has_window(pid);

        if there {
            self.shown.lock().unwrap().push(pid);
        }

        there
    }
}

/// Every outside dependency of the IDE, injected at startup.
pub struct Services {
    pub fs: Arc<dyn FileSystem>,
    pub scanner: Arc<dyn WorkspaceScanner>,
    pub clipboard: Box<dyn Clipboard>,
    pub clock: Arc<dyn Clock>,
    pub processes: Arc<dyn ProcessHost>,
    /// Closed while the open folder is not trusted: `processes` then
    /// starts nothing.
    pub gate: Arc<aide_process::Gate>,
    pub background: Arc<dyn Background>,
    pub system: Arc<dyn System>,
    /// Directory for per-user state (settings, layouts); `None` disables it.
    pub user_dir: Option<String>,
}

/// Services over an in-memory file system, for tests.
#[cfg(test)]
pub(crate) fn test_services(fs: aide_workspace::MemoryFs) -> Services {
    test_services_with(fs, aide_process::MockProcessHost::new())
}

/// A clock tests move by hand.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct ManualClock(std::sync::atomic::AtomicU64);

#[cfg(test)]
impl ManualClock {
    pub(crate) fn advance_ms(&self, ms: u64) {
        self.0.fetch_add(ms, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Like [`test_services`], with scripted programs.
#[cfg(test)]
pub(crate) fn test_services_with(fs: aide_workspace::MemoryFs, processes: aide_process::MockProcessHost) -> Services {
    let fs = Arc::new(fs);
    Services {
        processes: Arc::new(processes),
        gate: Arc::new(aide_process::Gate::opened()),
        background: Arc::new(InlineBackground),
        system: Arc::new(TestSystem::default()),
        fs: fs.clone(),
        scanner: Arc::new(crate::services::FsScanner(fs)),
        clipboard: Box::new(MemoryClipboard::default()),
        clock: Arc::new(aide_text::SystemClock),
        user_dir: Some("/user".to_string()),
    }
}

/// Scans by walking a [`FileSystem`]; used where no ignore rules apply.
#[cfg(test)]
pub(crate) struct FsScanner(pub Arc<dyn FileSystem>);

#[cfg(test)]
impl WorkspaceScanner for FsScanner {
    fn list(&self, folder: &str) -> Option<Vec<aide_workspace::ScanEntry>> {
        let depth = folder.matches('/').count() + 1;
        Some(self.scan(folder).into_iter().filter(|entry| entry.path.matches('/').count() == depth).collect())
    }

    fn scan(&self, root: &str) -> Vec<aide_workspace::ScanEntry> {
        let mut entries = Vec::new();
        let mut stack = vec![root.to_string()];

        while let Some(dir) = stack.pop() {
            for name in self.0.read_dir(&dir).unwrap_or_default() {
                let path = format!("{dir}/{name}");
                let is_dir = self.0.stat(&path).is_ok_and(|stat| stat.kind == aide_workspace::FileKind::Directory);
                entries.push(aide_workspace::ScanEntry { path: path.clone(), is_dir });

                if is_dir {
                    stack.push(path);
                }
            }
        }

        entries
    }
}
