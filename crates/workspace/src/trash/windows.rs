//! The Recycle Bin.

use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
};

/// `DRIVE_FIXED`: the only kind of drive that has a Recycle Bin.
const DRIVE_FIXED: u32 = 3;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Whether what is deleted from the drive of `path` (`C:\...`) can be
/// kept; on others Windows would delete it for good without a word.
fn has_recycle_bin(path: &str) -> bool {
    let root = path.get(..2).filter(|root| root.ends_with(':'));

    root.is_some_and(|root| {
        let name = wide(&format!("{root}\\\0"));
        // SAFETY: `name` ends with a zero and lives through the call.
        unsafe { GetDriveTypeW(name.as_ptr()) == DRIVE_FIXED }
    })
}

pub(super) fn move_to_trash(path: &str) -> Result<(), String> {
    let path = path.replace('/', "\\");

    if !has_recycle_bin(&path) {
        return Err("this drive has no Recycle Bin".to_string());
    }

    // A list of names, which ends with an empty one.
    let names = wide(&format!("{path}\0\0"));
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING;
    // SAFETY: the structure is plain data, valid when zeroed; the names
    // end with two zeros and live through the call.
    let (code, aborted) = unsafe {
        let mut operation: SHFILEOPSTRUCTW = std::mem::zeroed();
        operation.wFunc = FO_DELETE;
        operation.pFrom = names.as_ptr();
        operation.fFlags = flags as u16;
        (SHFileOperationW(&mut operation), operation.fAnyOperationsAborted)
    };

    match (code, aborted) {
        (0, 0) => Ok(()),
        (0, _) => Err("it was not moved to the Recycle Bin".to_string()),
        (code, _) => Err(format!("the Recycle Bin did not take it (error {code}); a program may have it open")),
    }
}
