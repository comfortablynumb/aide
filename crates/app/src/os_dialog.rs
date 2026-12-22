//! The operating system's own dialogs for choosing a folder or a file:
//! the Explorer dialog on Windows, Finder's on macOS, and the desktop's
//! (through `zenity` or `kdialog`) on Linux. They block until answered,
//! so they are shown from a background thread.

use crate::services::Pick;

fn title(what: &Pick) -> &'static str {
    match what {
        Pick::Folder => "Open Project",
        Pick::File => "Open File",
        Pick::Save(_) => "Save As",
    }
}

/// Shows the dialog. `Ok(None)` when it was cancelled, `Err` when the
/// system has no dialog to show.
pub fn pick(what: &Pick) -> Result<Option<String>, String> {
    imp::pick(what).map(|chosen| chosen.map(|path| path.replace('\\', "/")))
}

#[cfg(windows)]
mod imp {
    use super::{title, Pick};
    use windows::core::{Result, HSTRING};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM,
        FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    /// The window in front when it is one of ours: the dialog then opens
    /// over it and keeps it from being used until answered.
    fn owner() -> Option<HWND> {
        let mut process = 0u32;
        // SAFETY: both calls only read window state; `process` outlives them.
        let front = unsafe {
            let front = GetForegroundWindow();
            GetWindowThreadProcessId(front, Some(&mut process));
            front
        };
        (process == std::process::id() && !front.is_invalid()).then_some(front)
    }

    /// # Safety
    /// COM must be initialised on the calling thread.
    unsafe fn dialog_for(what: &Pick) -> Result<IFileDialog> {
        let Pick::Save(path) = what else {
            let open: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            return Ok(open.into());
        };
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        dialog.SetFileName(&HSTRING::from(name))?;
        let folder: Result<IShellItem> = SHCreateItemFromParsingName(&HSTRING::from(folder.replace('/', "\\")), None);

        if let Ok(folder) = folder {
            dialog.SetFolder(&folder)?;
        }

        Ok(dialog.into())
    }

    /// # Safety
    /// COM must be initialised on the calling thread.
    unsafe fn show(what: &Pick) -> Result<Option<String>> {
        let dialog = dialog_for(what)?;
        let folders = if *what == Pick::Folder { FOS_PICKFOLDERS } else { Default::default() };
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | folders)?;
        dialog.SetTitle(&HSTRING::from(title(what)))?;

        if dialog.Show(owner()).is_err() {
            // Closing the dialog without choosing is reported as an error.
            return Ok(None);
        }

        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(text)
    }

    pub fn pick(what: &Pick) -> std::result::Result<Option<String>, String> {
        // SAFETY: COM is initialised for this thread before the dialog is
        // used and released after the dialog object is gone.
        unsafe {
            let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let chosen = show(what).map_err(|error| format!("the file dialog failed: {error}"));

            if initialised {
                CoUninitialize();
            }

            chosen
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{title, Pick};
    use std::process::{Command, Stdio};

    /// Runs a dialog program that prints the chosen path. `None` when the
    /// program is not installed; `Some(None)` when nothing was chosen.
    fn ask(program: &str, args: &[String]) -> Option<Option<String>> {
        let output = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Some((output.status.success() && !path.is_empty()).then_some(path))
    }

    #[cfg(target_os = "macos")]
    pub fn pick(what: &Pick) -> Result<Option<String>, String> {
        let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let question = match what {
            Pick::Folder => "choose folder".to_string(),
            Pick::File => "choose file".to_string(),
            Pick::Save(path) => match path.rsplit_once('/') {
                Some((folder, name)) if !folder.is_empty() => {
                    format!("choose file name default name \"{}\" default location POSIX file \"{}\"", quoted(name), quoted(folder))
                }
                _ => format!("choose file name default name \"{}\"", quoted(path)),
            },
        };
        let script = format!("POSIX path of ({question} with prompt \"{}\")", title(what));
        ask("osascript", &["-e".to_string(), script]).ok_or_else(|| "osascript is not available".to_string())
    }

    #[cfg(not(target_os = "macos"))]
    pub fn pick(what: &Pick) -> Result<Option<String>, String> {
        let mut zenity = vec!["--file-selection".to_string(), format!("--title={}", title(what))];
        let mut kdialog = Vec::new();

        match what {
            Pick::Folder => {
                zenity.push("--directory".to_string());
                kdialog.push("--getexistingdirectory".to_string());
            }
            Pick::File => kdialog.push("--getopenfilename".to_string()),
            Pick::Save(path) => {
                zenity.extend(["--save".to_string(), "--confirm-overwrite".to_string(), format!("--filename={path}")]);
                kdialog.extend(["--getsavefilename".to_string(), path.clone()]);
            }
        }

        kdialog.extend(["--title".to_string(), title(what).to_string()]);
        let answer = ask("zenity", &zenity).or_else(|| ask("kdialog", &kdialog));
        answer.ok_or_else(|| "no file dialog found: install zenity or kdialog".to_string())
    }
}
