//! Moving files where the operating system keeps deleted ones: the
//! Recycle Bin of Windows, the Trash of macOS and of Linux desktops.

#[cfg(windows)]
#[path = "trash/windows.rs"]
mod system;

#[cfg(target_os = "macos")]
#[path = "trash/macos.rs"]
mod system;

#[cfg(any(all(unix, not(target_os = "macos")), test))]
#[path = "trash/freedesktop.rs"]
mod freedesktop;

use crate::error::WorkspaceError;

/// What the system calls the place deleted files go to.
pub const TRASH_NAME: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };

/// Moves a file or a folder to the trash, or leaves it where it is.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn move_to_trash(path: &str) -> Result<(), WorkspaceError> {
    system::move_to_trash(path).map_err(|reason| WorkspaceError::io(path, reason))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn move_to_trash(path: &str) -> Result<(), WorkspaceError> {
    let data = std::env::var("XDG_DATA_HOME").ok().filter(|dir| dir.starts_with('/'));
    let folder = data.or_else(|| std::env::var("HOME").ok().map(|home| format!("{home}/.local/share")));
    let folder = folder.ok_or_else(|| WorkspaceError::io(path, "there is no home folder to keep a Trash in"))?;
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|time| time.as_secs()).unwrap_or(0);
    freedesktop::move_to_trash(&crate::fs::RealFs, path, (&format!("{folder}/Trash"), seconds))
}
