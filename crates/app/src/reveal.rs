//! Shows a file in the file manager of the system.

use std::process::{Command, Stdio};

/// What the command is called: every system has its own name for it.
pub(crate) const TITLE: &str = if cfg!(windows) {
    "Show in Explorer"
} else if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else {
    "Show in File Manager"
};

fn start(command: &mut Command) -> Result<(), String> {
    let started = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    started.map(|_| ()).map_err(|error| format!("the file manager did not open: {error}"))
}

#[cfg(windows)]
pub(crate) fn show(path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Explorer reads its command line itself: only the path is quoted.
    start(Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.replace('/', "\\"))))
}

#[cfg(target_os = "macos")]
pub(crate) fn show(path: &str) -> Result<(), String> {
    start(Command::new("open").arg("-R").arg(path))
}

/// Asks the file manager to select the file; where none listens, the
/// folder is opened. Waits for the answer on a thread of its own.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn show(path: &str) -> Result<(), String> {
    const NAME: &str = "org.freedesktop.FileManager1";
    let folder = aide_workspace::parent_of(path).unwrap_or(path).to_string();
    // A comma would end the item of the list.
    let item = format!("array:string:{}", aide_lsp::path_to_uri(path).replace(',', "%2C"));
    std::thread::spawn(move || {
        let mut ask = Command::new("dbus-send");
        ask.args(["--session", "--print-reply", &format!("--dest={NAME}"), "/org/freedesktop/FileManager1", &format!("{NAME}.ShowItems"), &item, "string:"]);
        let answered = ask.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success());

        if !answered {
            let _ = start(Command::new("xdg-open").arg(folder));
        }
    });
    Ok(())
}
