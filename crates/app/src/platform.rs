use crate::menu_entry::AppMenu;
use crate::services::{as_text, Clipboard, Pick, Services, System};
use aide_process::{Gate, GatedHost, RealProcessHost};
use aide_text::SystemClock;
use aide_workspace::{normalize_path, IgnoreScanner, RealFs};
use std::sync::Arc;

/// The operating system clipboard; silently inert when it is unavailable.
pub struct SystemClipboard(Option<arboard::Clipboard>);

impl SystemClipboard {
    pub fn new() -> Self {
        Self(arboard::Clipboard::new().ok())
    }
}

impl Default for SystemClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Option<String> {
        self.0.as_mut()?.get_text().ok().or_else(|| as_text(&self.files()))
    }

    fn set(&mut self, text: &str) {
        if let Some(clipboard) = &mut self.0 {
            let _ = clipboard.set_text(text.to_string());
        }
    }

    fn files(&mut self) -> Vec<String> {
        let copied = self.0.as_mut().and_then(|clipboard| clipboard.get().file_list().ok()).unwrap_or_default();
        copied.iter().map(|path| normalize_path(&path.to_string_lossy())).collect()
    }

    fn set_files(&mut self, paths: &[String]) {
        if let Some(clipboard) = &mut self.0 {
            let _ = clipboard.set().file_list(paths);
        }
    }
}

/// The running process as the operating system sees it.
pub struct RealSystem {
    /// The shell asked for its `PATH`, until its answer is taken.
    shell: std::sync::Mutex<Option<std::process::Child>>,
}

impl RealSystem {
    fn new() -> Self {
        Self { shell: std::sync::Mutex::new(crate::shell_path::ask()) }
    }
}

impl System for RealSystem {
    fn holds_programs(&self) -> bool {
        cfg!(windows)
    }

    fn memory_bytes(&self) -> Option<u64> {
        memory_bytes()
    }

    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn awaits_environment(&self) -> bool {
        self.shell.lock().is_ok_and(|shell| shell.is_some())
    }

    fn adopt_environment(&self) {
        if let Some(shell) = self.shell.lock().ok().and_then(|mut shell| shell.take()) {
            crate::shell_path::adopt(shell);
        }
    }

    fn profile_method(&self) -> aide_profile::Method {
        aide_profile::Method::of_system()
    }

    fn sampler(&self) -> Option<Box<dyn aide_profile::Sampler>> {
        aide_profile::system_sampler()
    }

    fn decode_image(&self, bytes: &[u8]) -> Result<aide_gfx::DecodedImage, String> {
        aide_gfx::decode_image(bytes)
    }

    fn command_key(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn open_instance(&self, folder: &str) -> Result<(), String> {
        use std::process::{Command, Stdio};
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        let started = Command::new(program).arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        started.map(|_| ()).map_err(|error| format!("cannot start another AIDE window: {error}"))
    }

    fn code_fonts(&self) -> Vec<aide_ui::FontFile> {
        aide_gfx::installed_code_fonts()
    }

    fn processes(&self) -> Vec<crate::processes::ProcessInfo> {
        crate::processes::running()
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        open_url(url)
    }

    fn notify(&self, news: &crate::news::News, opened: crate::news::Opened) {
        crate::news::platform::show(news, opened);
    }

    fn withdraw_news(&self) {
        crate::news::platform::withdraw();
    }

    fn show_in_folder(&self, path: &str) -> Result<(), String> {
        crate::reveal::show(path)
    }

    fn pick(&self, what: &Pick) -> Result<Option<String>, String> {
        crate::os_dialog::pick(what)
    }

    fn pid(&self) -> u32 {
        std::process::id()
    }

    fn lists_projects(&self) -> bool {
        cfg!(any(windows, target_os = "macos"))
    }

    fn app_menu(&self) -> AppMenu {
        match (cfg!(windows), cfg!(target_os = "macos")) {
            (true, _) => AppMenu::Start,
            (_, true) => AppMenu::Bundles,
            _ => AppMenu::Desktop,
        }
    }

    #[cfg(windows)]
    fn save_shortcut(&self, file: &str, program: &str) -> Result<(), String> {
        crate::shortcut_win::save(file, program)
    }

    #[cfg(target_os = "macos")]
    fn watch_quit(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        crate::quit_mac::watch(waker);
    }

    #[cfg(target_os = "macos")]
    fn set_unsaved(&self, unsaved: bool) {
        crate::quit_mac::set_unsaved(unsaved);
    }

    #[cfg(target_os = "macos")]
    fn quit_asked(&self) -> bool {
        crate::quit_mac::take_request()
    }

    #[cfg(target_os = "macos")]
    fn watch_projects(&self, source: crate::taskbar::ProjectSource) {
        crate::taskbar_mac::watch_projects(source);
    }

    #[cfg(target_os = "macos")]
    fn watch_icon(&self, last_used: crate::taskbar::LastUsed) {
        crate::taskbar_mac::watch_icon(last_used);
    }

    #[cfg(target_os = "macos")]
    fn has_window(&self, pid: u32) -> bool {
        crate::taskbar_mac::has_window(pid)
    }

    #[cfg(target_os = "macos")]
    fn show_window(&self, pid: u32) -> bool {
        crate::taskbar_mac::show_window(pid)
    }

    #[cfg(windows)]
    fn list_projects(&self, lists: &crate::taskbar::ProjectLists) {
        crate::taskbar_win::list_projects(lists);
    }

    #[cfg(windows)]
    fn has_window(&self, pid: u32) -> bool {
        crate::taskbar_win::has_window(pid)
    }

    #[cfg(windows)]
    fn show_window(&self, pid: u32) -> bool {
        crate::taskbar_win::show_window(pid)
    }
}

/// Hands an address to the program that opens web pages.
#[cfg(windows)]
fn open_url(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, url) = (wide("open"), wide(url));
    // SAFETY: both texts end with a zero and live through the call; the
    // other pointers may be null.
    let code = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), url.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };

    // Above 32 it worked.
    match code as usize > 32 {
        true => Ok(()),
        false => Err("the browser did not open".to_string()),
    }
}

#[cfg(not(windows))]
fn open_url(url: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let started = Command::new(program).arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    started.map(|_| ()).map_err(|error| format!("the browser did not open: {error}"))
}

/// The working set: the memory of the process that is in RAM.
#[cfg(windows)]
fn memory_bytes() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the counters are plain numbers, valid when zeroed, and the
    // call writes at most `size` bytes into them for our own process.
    let counters = unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) != 0).then_some(counters)
    };
    counters.map(|counters| counters.WorkingSetSize as u64)
}

/// The resident set, from `/proc/self/statm` (second field, in pages).
#[cfg(target_os = "linux")]
fn memory_bytes() -> Option<u64> {
    const PAGE: u64 = 4096;
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    statm.split_whitespace().nth(1)?.parse::<u64>().ok().map(|pages| pages * PAGE)
}

/// The resident size, from the task information of the process.
#[cfg(target_os = "macos")]
fn memory_bytes() -> Option<u64> {
    extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut std::ffi::c_void, size: i32) -> i32;
    }
    const PROC_PIDTASKINFO: i32 = 4;
    let mut info = [0u64; TASK_INFO_WORDS];
    let size = std::mem::size_of_val(&info) as i32;
    // SAFETY: `info` is `size` bytes of plain numbers, as large as the
    // `proc_taskinfo` the call fills in for our own process.
    let written = unsafe { proc_pidinfo(std::process::id() as i32, PROC_PIDTASKINFO, 0, info.as_mut_ptr().cast(), size) };
    resident_bytes(&info, written)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn memory_bytes() -> Option<u64> {
    None
}

/// Size of the macOS `proc_taskinfo` in 8-byte words: six 64-bit numbers
/// (virtual size, resident size, four times) and twelve 32-bit counters.
#[cfg(any(target_os = "macos", test))]
const TASK_INFO_WORDS: usize = 12;

/// The resident size in a `proc_taskinfo`, its second number, when the
/// system filled all of it in (`written` bytes).
#[cfg(any(target_os = "macos", test))]
fn resident_bytes(info: &[u64; TASK_INFO_WORDS], written: i32) -> Option<u64> {
    (written as usize == std::mem::size_of_val(info)).then_some(info[1]).filter(|bytes| *bytes > 0)
}

/// What Windows knows the app by: one taskbar group and one Jump List.
#[cfg(windows)]
pub(crate) const APP_ID: &str = "Aide.Ide";

/// Tells Windows that every AIDE window belongs to one application, so
/// the taskbar keeps the windows of all running instances in one group.
#[cfg(windows)]
pub fn group_instances() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let id: Vec<u16> = APP_ID.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `id` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

/// Other desktops group windows by the program they belong to.
#[cfg(not(windows))]
pub fn group_instances() {}

/// Services backed by the real file system, clock and clipboard.
pub fn real_services(clipboard: Box<dyn Clipboard>) -> Services {
    let gate = Arc::new(Gate::default());
    gate.set_open(true);
    Services {
        fs: Arc::new(RealFs),
        scanner: Arc::new(IgnoreScanner),
        clipboard,
        clock: Arc::new(SystemClock),
        processes: Arc::new(GatedHost::new(Arc::new(RealProcessHost), gate.clone())),
        gate,
        background: Arc::new(crate::services::ThreadBackground),
        system: Arc::new(RealSystem::new()),
        user_dir: user_dir(),
    }
}

/// Per-user state directory: `%APPDATA%/aide` or `~/.local/share/aide`.
/// Path of the running executable, for starting the MCP bridge.
pub fn own_executable() -> Option<String> {
    std::env::current_exe().ok().map(|path| path.to_string_lossy().replace('\\', "/"))
}

fn user_dir() -> Option<String> {
    let base = std::env::var("APPDATA").ok().or_else(|| std::env::var("HOME").ok().map(|home| format!("{home}/.local/share")))?;
    Some(format!("{}/aide", normalize_path(&base)))
}

/// Binds the MCP listener on loopback only.
pub fn bind_loopback(port: u16) -> Result<std::net::TcpListener, String> {
    std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|error| format!("cannot listen on 127.0.0.1:{port}: {error}"))
}

/// A fresh 128-bit access token from the operating system's generator.
pub fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| format!("no secure randomness: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Lets the program print to the terminal it was started from. On Windows
/// it is a window program, which has no console of its own accord; output
/// sent to a file or a pipe goes there as it is.
#[cfg(windows)]
pub fn attach_terminal() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // SAFETY: takes no pointers; it fails harmlessly when there is no
    // terminal or it is attached already.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(not(windows))]
pub fn attach_terminal() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resident_size_is_read_from_a_complete_answer_only() {
        let mut info = [0u64; TASK_INFO_WORDS];
        info[0] = 400 << 20;
        info[1] = 90 << 20;
        assert_eq!(resident_bytes(&info, 96), Some(90 << 20));
        assert_eq!(resident_bytes(&info, 0), None, "the call failed");
        assert_eq!(resident_bytes(&info, 48), None, "an answer of another shape");
        assert_eq!(resident_bytes(&[0; TASK_INFO_WORDS], 96), None);
    }
}
