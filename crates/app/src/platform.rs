use crate::services::{Clipboard, Pick, Services, System};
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
        self.0.as_mut()?.get_text().ok()
    }

    fn set(&mut self, text: &str) {
        if let Some(clipboard) = &mut self.0 {
            let _ = clipboard.set_text(text.to_string());
        }
    }
}

/// The running process as the operating system sees it.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealSystem;

impl System for RealSystem {
    fn memory_bytes(&self) -> Option<u64> {
        memory_bytes()
    }

    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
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

    fn pick(&self, what: &Pick) -> Result<Option<String>, String> {
        crate::os_dialog::pick(what)
    }

    fn pid(&self) -> u32 {
        std::process::id()
    }

    fn lists_projects(&self) -> bool {
        cfg!(any(windows, target_os = "macos"))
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

/// Around the `PATH` in what the shell is asked to print, so that the
/// greetings of its start-up files can be told apart from it.
#[cfg(any(target_os = "macos", test))]
const PATH_MARK: &str = "__AIDE_PATH__";

/// The `PATH` in what the shell printed: the text between the marks.
#[cfg(any(target_os = "macos", test))]
fn printed_path(output: &str) -> Option<String> {
    let path = output.split(PATH_MARK).nth(1)?.trim();
    (!path.is_empty()).then(|| path.to_string())
}

/// An application started from the Dock or Finder gets the bare `PATH`
/// of the system, without the folders of the toolchains (cargo, go,
/// language servers). It takes the one the user's shell sets up.
/// Started from a shell (which sets `SHLVL`), the `PATH` is right.
#[cfg(target_os = "macos")]
fn adopt_shell_path() {
    use std::process::{Command, Stdio};

    if std::env::var_os("SHLVL").is_some() {
        return;
    }

    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let print = format!("printf '{PATH_MARK}%s{PATH_MARK}' \"$PATH\"");
    let run = Command::new(shell).args(["-ilc", &print]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let path = run.ok().and_then(|output| printed_path(&String::from_utf8_lossy(&output.stdout)));

    if let Some(path) = path {
        // Before any thread is started: nothing else reads the
        // environment yet.
        std::env::set_var("PATH", path);
    }
}

#[cfg(not(target_os = "macos"))]
fn adopt_shell_path() {}

/// Services backed by the real file system, clock and clipboard.
pub fn real_services(clipboard: Box<dyn Clipboard>) -> Services {
    adopt_shell_path();
    Services {
        fs: Arc::new(RealFs),
        scanner: Arc::new(IgnoreScanner),
        clipboard,
        clock: Arc::new(SystemClock),
        processes: Arc::new(aide_process::RealProcessHost),
        background: Arc::new(crate::services::ThreadBackground),
        system: Arc::new(RealSystem),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_taken_from_between_the_marks_of_what_the_shell_printed() {
        let printed = format!("Welcome back!\n{PATH_MARK}/opt/homebrew/bin:/usr/bin{PATH_MARK}bye");
        assert_eq!(printed_path(&printed).as_deref(), Some("/opt/homebrew/bin:/usr/bin"));
        assert_eq!(printed_path("zsh: no such option"), None);
        assert_eq!(printed_path(&format!("{PATH_MARK}{PATH_MARK}")), None);
    }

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
