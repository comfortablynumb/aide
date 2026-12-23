//! The programs running on this computer, for attaching the debugger.

use serde::Serialize;

/// A running program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Its program file; empty when the system does not tell.
    pub path: String,
}

/// Reads the output of `ps -axwwo pid=,args=`.
#[cfg(any(unix, test))]
fn parse_ps(text: &str) -> Vec<ProcessInfo> {
    let process = |line: &str| {
        let (pid, command) = line.trim_start().split_once(' ')?;
        let path = command.trim_start().split(' ').next()?;
        // Threads of the kernel are shown as [name].
        let named = !path.is_empty() && !path.starts_with('[');
        named.then(|| ProcessInfo { pid: pid.parse().unwrap_or(0), name: aide_workspace::file_name_of(path).to_string(), path: path.to_string() })
    };
    text.lines().filter_map(process).filter(|process| process.pid > 0).collect()
}

/// The running programs, those of other users as far as they show.
#[cfg(unix)]
pub(crate) fn running() -> Vec<ProcessInfo> {
    let output = std::process::Command::new("ps").args(["-axwwo", "pid=,args="]).output();
    output.map(|output| parse_ps(&String::from_utf8_lossy(&output.stdout))).unwrap_or_default()
}

/// The running programs whose file the user may see; the system's own
/// do not let themselves be debugged either.
#[cfg(windows)]
pub(crate) fn running() -> Vec<ProcessInfo> {
    use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
    let mut ids = vec![0u32; 4096];
    let mut bytes = 0u32;
    // SAFETY: the buffer is as long as the size given with it.
    let listed = unsafe { EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut bytes) };

    if listed == 0 {
        return Vec::new();
    }

    ids.truncate(bytes as usize / 4);
    let process = |pid: u32| {
        let path = program_of(pid)?;
        Some(ProcessInfo { pid, name: aide_workspace::file_name_of(&path).to_string(), path })
    };
    ids.into_iter().filter_map(process).collect()
}

/// The program file of the process `pid`.
#[cfg(windows)]
fn program_of(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    // SAFETY: the handle is checked and closed; `length` is the size of `name`.
    let found = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);

        if process.is_null() {
            return None;
        }

        let found = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut length);
        CloseHandle(process);
        found
    };
    (found != 0).then(|| aide_workspace::normalize_path(&String::from_utf16_lossy(&name[..length as usize])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_ps() {
        let text = "    1 /sbin/launchd\n  812 /Applications/App.app/Contents/MacOS/App --flag x\n    2 [kthreadd]\n 90 node server.js\n";
        let found = parse_ps(text);
        let shown: Vec<(u32, &str)> = found.iter().map(|process| (process.pid, process.name.as_str())).collect();
        assert_eq!(shown, [(1, "launchd"), (812, "App"), (90, "node")]);
        assert_eq!(found[1].path, "/Applications/App.app/Contents/MacOS/App");
    }
}
