//! The Trash of Linux desktops: the file goes to `files/`, a note about
//! where it came from to `info/` (the freedesktop.org specification), so
//! that every file manager can put it back.

use crate::error::WorkspaceError;
use crate::fileops::free_path;
use crate::fs::FileSystem;
use crate::paths::file_name_of;

const DAY: u64 = 86_400;

/// Year, month and day of a day counted from the start of 1970.
fn date(days: u64) -> (u64, u64, u64) {
    // Counted from March 1st of the year 0, so that leap days come last.
    let days = days + 719_468;
    let (era, of_era) = (days / 146_097, days % 146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + u64::from(month <= 2), month, day)
}

/// `2026-12-23T18:05:09`.
fn timestamp(seconds: u64) -> String {
    let ((year, month, day), clock) = (date(seconds / DAY), seconds % DAY);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", clock / 3600, clock / 60 % 60, clock % 60)
}

/// `path` as in a URL: other than plain characters as `%20`.
fn escaped(path: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte);
    path.bytes().map(|byte| if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// Moves `path` into the trash in `folder`, at a time in seconds since 1970.
pub(super) fn move_to_trash(fs: &dyn FileSystem, path: &str, (folder, seconds): (&str, u64)) -> Result<(), WorkspaceError> {
    let (files, info) = (format!("{folder}/files"), format!("{folder}/info"));
    fs.create_dir_all(&files)?;
    fs.create_dir_all(&info)?;
    let target = free_path(fs, &files, file_name_of(path));
    let note = format!("{info}/{}.trashinfo", file_name_of(&target));
    fs.write(&note, format!("[Trash Info]\nPath={}\nDeletionDate={}\n", escaped(path), timestamp(seconds)).as_bytes())?;

    fs.rename(path, &target).inspect_err(|_| {
        let _ = fs.remove(&note);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::MemoryFs;

    #[test]
    fn a_deleted_file_is_kept_with_a_note_of_where_it_was() {
        let fs = MemoryFs::new().with_file("/w/my notes.md", "one").with_file("/t/files/my notes.md", "older");
        move_to_trash(&fs, "/w/my notes.md", ("/t", 1_798_049_109)).unwrap();
        assert!(!fs.exists("/w/my notes.md"));
        assert_eq!(fs.read_to_string("/t/files/my notes.md").unwrap(), "older", "nothing in the trash is replaced");
        let kept = fs.read_dir("/t/files").unwrap().into_iter().find(|name| name != "my notes.md").unwrap();
        assert_eq!(fs.read_to_string(&format!("/t/files/{kept}")).unwrap(), "one");
        let note = fs.read_to_string(&format!("/t/info/{kept}.trashinfo")).unwrap();
        assert_eq!(note, "[Trash Info]\nPath=/w/my%20notes.md\nDeletionDate=2026-12-23T18:05:09\n");
    }

    #[test]
    fn nothing_is_left_behind_when_the_file_cannot_be_moved() {
        let fs = MemoryFs::new();
        assert!(move_to_trash(&fs, "/w/gone.md", ("/t", 0)).is_err());
        assert!(fs.read_dir("/t/info").unwrap().is_empty());
    }

    #[test]
    fn dates_know_leap_years() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00");
        assert_eq!(timestamp(951_782_400), "2000-02-29T00:00:00");
        assert_eq!(timestamp(951_868_800), "2000-03-01T00:00:00");
    }
}
