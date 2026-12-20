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

    fn open_instance(&self, folder: &str) -> Result<(), String> {
        use std::process::{Command, Stdio};
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        let started = Command::new(program).arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        started.map(|_| ()).map_err(|error| format!("cannot start another AIDE window: {error}"))
    }

    fn pick(&self, what: Pick) -> Result<Option<String>, String> {
        crate::os_dialog::pick(what)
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

#[cfg(not(any(windows, target_os = "linux")))]
fn memory_bytes() -> Option<u64> {
    None
}

/// Tells Windows that every AIDE window belongs to one application, so
/// the taskbar keeps the windows of all running instances in one group.
#[cfg(windows)]
pub fn group_instances() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let id: Vec<u16> = "Aide.Ide".encode_utf16().chain(std::iter::once(0)).collect();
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
