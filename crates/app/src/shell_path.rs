//! The `PATH` of an application started from the Dock or Finder of
//! macOS: the system gives it a bare one, without the folders of the
//! toolchains (cargo, go, language servers), so the user's shell is
//! asked for the one it sets up. A shell can take seconds to start; it is
//! asked first thing, and its answer is taken once it is needed.

use std::process::{Child, Command, Stdio};

/// Around the `PATH` in what the shell is asked to print, so that the
/// greetings of its start-up files can be told apart from it.
const PATH_MARK: &str = "__AIDE_PATH__";
/// Set once the `PATH` is right, for the instances this one starts.
const ADOPTED: &str = "AIDE_SHELL_PATH";

/// The `PATH` in what the shell printed: the text between the marks.
fn printed_path(output: &str) -> Option<String> {
    let path = output.split(PATH_MARK).nth(1)?.trim();
    (!path.is_empty()).then(|| path.to_string())
}

/// Starts the shell that will tell its `PATH`. Nothing to ask when the
/// app was started from a shell (which sets `SHLVL`) or by an instance
/// that has asked already.
pub(crate) fn ask() -> Option<Child> {
    let known = std::env::var_os("SHLVL").is_some() || std::env::var_os(ADOPTED).is_some();

    if known || !cfg!(target_os = "macos") {
        return None;
    }

    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let print = format!("printf '{PATH_MARK}%s{PATH_MARK}' \"$PATH\"");
    Command::new(shell).args(["-ilc", &print]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()
}

/// Waits for the answer and makes it the `PATH` of this process.
pub(crate) fn adopt(shell: Child) {
    let output = shell.wait_with_output().ok();

    if let Some(path) = output.and_then(|output| printed_path(&String::from_utf8_lossy(&output.stdout))) {
        std::env::set_var("PATH", path);
        std::env::set_var(ADOPTED, "1");
    }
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
}
