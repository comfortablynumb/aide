//! What AIDE can do itself when debugging cannot start because a tool is
//! missing or does not fit: instead of telling the user what to install,
//! it offers to run the installer and then starts debugging again.

use aide_process::CommandSpec;
use aide_runner::Toolchain;

/// An installer AIDE can run to make debugging work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remedy {
    /// What is wrong, in one sentence.
    pub problem: String,
    /// What accepting does, e.g. "Install Delve".
    pub label: String,
    pub command: CommandSpec,
}

impl Remedy {
    fn new(problem: impl Into<String>, label: impl Into<String>, command: &str) -> Self {
        let mut words = command.split(' ').map(str::to_string);
        let program = words.next().unwrap_or_default();
        Self { problem: problem.into(), label: label.into(), command: CommandSpec::new(program).args(words) }
    }
}

const DELVE_PACKAGE: &str = "github.com/go-delve/delve/cmd/dlv";
const WINGET: &str = "winget install -e --source winget --disable-interactivity --id";
/// The Python runtime the LLDB of LLVM for Windows is built against.
pub(crate) const LLDB_PYTHON: &str = "python310.dll";

/// The installer for a debug adapter that is not there at all. `has`
/// tells whether a program is on the search path.
pub fn for_missing_adapter(toolchain: Toolchain, has: &dyn Fn(&str) -> bool) -> Option<Remedy> {
    let problem = match toolchain {
        Toolchain::Go => "Debugging Go needs Delve (dlv), which is not installed",
        _ => "Debugging needs LLDB (lldb-dap), which is not installed",
    };

    match toolchain {
        Toolchain::Go if has("go") => Some(Remedy::new(problem, "Install Delve", &format!("go install {DELVE_PACKAGE}@latest"))),
        Toolchain::Go => None,
        _ if has("winget") => Some(Remedy::new(problem, "Install LLVM (with LLDB)", &format!("{WINGET} LLVM.LLVM"))),
        _ if has("brew") => Some(Remedy::new(problem, "Install LLVM (with LLDB)", "brew install llvm")),
        _ => None,
    }
}

/// The number after `prefix` in `text`, up to the next character that is
/// not a digit: `number_after("go1.25.4", "go1.")` is 25.
fn number_after(text: &str, prefix: &str) -> Option<u32> {
    let rest = &text[text.find(prefix)? + prefix.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Delve refuses a Go toolchain older than it supports. Each Delve
/// release drops one Go release, so the Delve that many releases back
/// fits: Delve 1.28 wanting Go 1.26 means Delve 1.27 for Go 1.25.
pub fn for_delve_too_new(failure: &str, delve_version: &str) -> Option<Remedy> {
    if !failure.contains("too old for this version of Delve") {
        return None;
    }

    let go = number_after(failure, "go1.")?;
    let wanted = number_after(failure, "minimum supported version 1.")?;
    let delve = number_after(delve_version, "Version: 1.")?;
    let fitting = delve.checked_sub(wanted.checked_sub(go)?)?;
    let problem = format!("Delve 1.{delve} is too new for Go 1.{go}: it needs Go 1.{wanted} or later");
    Some(Remedy::new(problem, format!("Install Delve 1.{fitting}, which works with Go 1.{go}"), &format!("go install {DELVE_PACKAGE}@v1.{fitting}.0")))
}

/// LLDB that exits at once on Windows lacks the Python runtime it was
/// built against; `has_python` tells whether AIDE found that runtime.
pub fn for_silent_adapter(adapter: &str, has_python: bool, has: &dyn Fn(&str) -> bool) -> Option<Remedy> {
    let applies = adapter.contains("lldb") && !has_python && has("winget");
    let problem = format!("{adapter} could not start: it needs the Python 3.10 runtime ({LLDB_PYTHON}), which is not installed");
    applies.then(|| Remedy::new(problem, "Install Python 3.10 (used by LLDB only)", &format!("{WINGET} Python.Python.3.10")))
}

/// Folders where the Python 3.10 installers put the runtime.
pub fn python_folders(local_app_data: Option<&str>) -> Vec<String> {
    let per_user = local_app_data.map(|folder| format!("{}/Programs/Python/Python310", folder.replace('\\', "/")));
    per_user.into_iter().chain(["C:/Program Files/Python310".to_string(), "C:/Python310".to_string()]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has<'a>(installed: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
        move |name| installed.contains(&name)
    }

    #[test]
    fn a_missing_adapter_gets_the_installer_of_the_system() {
        let delve = for_missing_adapter(Toolchain::Go, &has(&["go"])).unwrap();
        assert_eq!(delve.command.display(), "go install github.com/go-delve/delve/cmd/dlv@latest");
        assert_eq!(for_missing_adapter(Toolchain::Go, &has(&["winget"])), None, "Delve cannot be built without Go");
        let llvm = for_missing_adapter(Toolchain::Cargo, &has(&["winget", "brew"])).unwrap();
        assert!(llvm.command.display().ends_with("--id LLVM.LLVM") && llvm.label.contains("LLVM"));
        assert_eq!(for_missing_adapter(Toolchain::CMake, &has(&["brew"])).unwrap().command.display(), "brew install llvm");
        assert_eq!(for_missing_adapter(Toolchain::Cargo, &has(&[])), None);
    }

    #[test]
    fn a_delve_too_new_for_go_is_replaced_by_the_one_that_fits() {
        let failure = "Failed to launch: Go version go1.25.4 is too old for this version of Delve (minimum supported version 1.26, suppress ...)";
        let remedy = for_delve_too_new(failure, "Delve Debugger\nVersion: 1.28.0\nBuild: $Id$").unwrap();
        assert_eq!(remedy.command.display(), "go install github.com/go-delve/delve/cmd/dlv@v1.27.0");
        assert_eq!(remedy.problem, "Delve 1.28 is too new for Go 1.25: it needs Go 1.26 or later");
        assert_eq!(for_delve_too_new("could not launch process: not an executable", "Version: 1.28.0"), None);
        assert_eq!(for_delve_too_new(failure, "no version here"), None);
    }

    #[test]
    fn lldb_without_its_python_gets_python() {
        let remedy = for_silent_adapter("lldb-dap", false, &has(&["winget"])).unwrap();
        assert!(remedy.command.display().ends_with("--id Python.Python.3.10") && remedy.problem.contains("python310.dll"));
        assert_eq!(for_silent_adapter("lldb-dap", true, &has(&["winget"])), None);
        assert_eq!(for_silent_adapter("gdb", false, &has(&["winget"])), None);
        assert_eq!(for_silent_adapter("lldb-dap", false, &has(&[])), None);
    }

    #[test]
    fn python_is_looked_for_where_its_installers_put_it() {
        let folders = python_folders(Some("C:\\Users\\me\\AppData\\Local"));
        assert_eq!(folders[0], "C:/Users/me/AppData/Local/Programs/Python/Python310");
        assert_eq!(python_folders(None).len(), 2);
    }
}
