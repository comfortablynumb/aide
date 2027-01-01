//! Earlier versions of files, kept without git: whenever a file gets a
//! new text, the one it had is put into a folder of the user. Versions
//! only live on disk; nothing of them stays in memory.

use crate::compare::Side;
use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use crate::util::{count_of, hash_of, smallest_edit};
use aide_workspace::{file_name_of, is_binary, FileSystem};
use serde::Serialize;
use std::sync::Arc;

/// Folder below that of the user.
const FOLDER: &str = "local-history";
/// Larger files are not kept.
const MAX_BYTES: usize = 1024 * 1024;
/// Versions of one file, and what all of them may take together.
const MAX_VERSIONS: usize = 50;
const MAX_TOTAL: u64 = 200 * 1024 * 1024;
const DAYS: u64 = 30;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// A text that only lived this long until the next save is not kept, so
/// that saving often does not fill the list.
const SETTLED_MS: u64 = 30_000;

/// What gave the file another text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Saved,
    /// Another program, a coding agent in a terminal for example.
    Outside,
    Agent,
    Git,
    Replaced,
    /// A file it names got another name.
    Renamed,
    /// A rename or a fix in several files.
    Refactored,
}

impl Reason {
    const ALL: [Reason; 7] = [Reason::Saved, Reason::Outside, Reason::Agent, Reason::Git, Reason::Replaced, Reason::Renamed, Reason::Refactored];

    fn name(self) -> &'static str {
        match self {
            Reason::Saved => "saved",
            Reason::Outside => "outside",
            Reason::Agent => "agent",
            Reason::Git => "git",
            Reason::Replaced => "replaced",
            Reason::Renamed => "renamed",
            Reason::Refactored => "refactored",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Reason::Saved => "before it was saved",
            Reason::Outside => "before a change outside AIDE",
            Reason::Agent => "before an agent changed it",
            Reason::Git => "before a Git command",
            Reason::Replaced => "before Replace in Files",
            Reason::Renamed => "before it followed a renamed file",
            Reason::Refactored => "before a change in several files",
        }
    }
}

/// A text the file had until `until_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    /// The file that holds it.
    pub stored: String,
    pub until_ms: u64,
    pub reason: Reason,
}

#[derive(Debug, Default)]
pub struct LocalHistory {
    /// The file whose versions are listed.
    path: Option<String>,
    /// Whether old versions were cleared away since the start.
    tidied: bool,
}

/// Name of the folder for the versions of `path`: readable, and different
/// for files of the same name.
fn folder_of(path: &str) -> String {
    format!("{}-{:016x}", file_name_of(path), hash_of(path.bytes()))
}

fn version_of(folder: &str, name: &str) -> Option<Version> {
    let (until, reason) = name.split_once('-')?;
    let reason = Reason::ALL.into_iter().find(|known| known.name() == reason)?;
    Some(Version { stored: format!("{folder}/{name}"), until_ms: until.parse().ok()?, reason })
}

/// The versions in a folder, the newest first.
fn versions_in(fs: &dyn FileSystem, folder: &str) -> Vec<Version> {
    let mut found: Vec<Version> = fs.read_dir(folder).unwrap_or_default().iter().filter_map(|name| version_of(folder, name)).collect();
    found.sort_by_key(|version| std::cmp::Reverse(version.until_ms));
    found
}

/// Stores the text a file had, unless it is the newest one already.
fn store(fs: &dyn FileSystem, folder: &str, bytes: &[u8], (until_ms, reason): (u64, Reason)) {
    let known = versions_in(fs, folder);
    let recent = known.first().is_some_and(|newest| reason == Reason::Saved && until_ms.saturating_sub(newest.until_ms) < SETTLED_MS);

    if recent || known.first().is_some_and(|newest| fs.read(&newest.stored).is_ok_and(|stored| stored == bytes)) {
        return;
    }

    // Never the same moment twice, or one would take the other's place.
    let until_ms = known.first().map_or(until_ms, |newest| until_ms.max(newest.until_ms + 1));
    let written = fs.create_dir_all(folder).and_then(|()| fs.write(&format!("{folder}/{until_ms:013}-{}", reason.name()), bytes));

    if written.is_ok() {
        known.iter().skip(MAX_VERSIONS - 1).for_each(|version| drop(fs.remove(&version.stored)));
    }
}

/// Removes versions that are too old, and the oldest while all of them
/// take too much room.
fn tidy(fs: &dyn FileSystem, home: &str, now_ms: u64, days: u64) {
    let mut kept: Vec<(u64, u64, String)> = Vec::new();

    for name in fs.read_dir(home).unwrap_or_default() {
        let folder = format!("{home}/{name}");
        let versions = versions_in(fs, &folder);
        let (old, recent): (Vec<_>, Vec<_>) = versions.into_iter().partition(|version| now_ms.saturating_sub(version.until_ms) > days * DAY_MS);

        if recent.is_empty() && !old.is_empty() {
            let _ = fs.remove(&folder);
            continue;
        }

        old.iter().for_each(|version| drop(fs.remove(&version.stored)));
        kept.extend(recent.into_iter().map(|version| (version.until_ms, fs.stat(&version.stored).map_or(0, |stat| stat.len), version.stored)));
    }

    kept.sort_by_key(|(until_ms, _, _)| std::cmp::Reverse(*until_ms));
    let mut total = 0;

    for (_, bytes, stored) in kept {
        total += bytes;

        if total > MAX_TOTAL {
            let _ = fs.remove(&stored);
        }
    }
}

/// How long ago something was, in words.
fn age(ms: u64) -> String {
    match ms / 60_000 {
        0 => "just now".to_string(),
        minutes @ 1..60 => format!("{} ago", count_of(minutes as usize, "minute", "s")),
        minutes @ 60..1440 => format!("{} ago", count_of((minutes / 60) as usize, "hour", "s")),
        minutes => format!("{} ago", count_of((minutes / 1440) as usize, "day", "s")),
    }
}

/// Puts earlier texts away from a worker thread.
pub(crate) struct Keeper {
    fs: Arc<dyn FileSystem>,
    home: String,
    now_ms: u64,
    reason: Reason,
}

impl Keeper {
    /// Keeps `bytes` as what the file `path` held until now.
    pub(crate) fn keep(&self, path: &str, bytes: &[u8]) {
        if is_kept(bytes) {
            store(self.fs.as_ref(), &format!("{}/{}", self.home, folder_of(path)), bytes, (self.now_ms, self.reason));
        }
    }
}

/// Whether versions of such a file are kept at all.
fn is_kept(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= MAX_BYTES && !is_binary(bytes)
}

impl Ide {
    /// Keeps versions for a worker; `None` when none are kept.
    pub(crate) fn keeper(&self, reason: Reason) -> Option<Keeper> {
        Some(Keeper { fs: self.services.fs.clone(), home: self.history_home()?, now_ms: self.services.clock.now_ms(), reason })
    }

    /// Where versions are kept; `None` when they are not.
    fn history_home(&self) -> Option<String> {
        let (project, user) = (&self.settings.project.local_history, &self.settings.user.local_history);
        let enabled = project.enabled.or(user.enabled).unwrap_or(true);
        self.services.user_dir.as_ref().filter(|_| enabled).map(|dir| format!("{dir}/{FOLDER}"))
    }

    /// Keeps the text the file `path` has on disk; to be called right
    /// before something else is written there.
    pub(crate) fn keep_version(&mut self, path: &str, reason: Reason) {
        if reason != Reason::Agent {
            self.note_user_edit(path);
        }

        if self.history_home().is_none() || !self.services.fs.stat(path).is_ok_and(|stat| (1..=MAX_BYTES as u64).contains(&stat.len)) {
            return;
        }

        if let Ok(bytes) = self.services.fs.read(path) {
            self.keep_text(path, bytes, reason);
        }
    }

    /// Before a tab is saved: keeps what the file held, if that differs.
    pub(crate) fn keep_saved(&mut self, index: usize, path: &str) {
        let same = self.editors.document(index).is_some_and(|document| !document.buffer().is_dirty());

        if !same {
            self.keep_version(path, Reason::Saved);
        }
    }

    /// A file got another text while it is open: keeps that of the tab.
    pub(crate) fn keep_tab(&mut self, index: usize, reason: Reason) {
        let Some((path, bytes)) = self.editors.document(index).and_then(|document| Some((document.path.clone()?, document.bytes_for_save().0))) else {
            return;
        };
        self.keep_text(&path, bytes, reason);
    }

    /// Keeps `bytes` as what the file `path` held until now.
    pub(crate) fn keep_text(&mut self, path: &str, bytes: Vec<u8>, reason: Reason) {
        let Some(home) = self.history_home() else {
            return;
        };

        if !is_kept(&bytes) {
            return;
        }

        let days = self.settings.user.local_history.days.unwrap_or(DAYS);
        let (fs, now, first) = (self.services.fs.clone(), self.services.clock.now_ms(), !std::mem::replace(&mut self.editors.versions.tidied, true));
        let folder = format!("{home}/{}", folder_of(path));
        self.services.background.spawn(Box::new(move || {
            store(fs.as_ref(), &folder, &bytes, (now, reason));

            if first {
                tidy(fs.as_ref(), &home, now, days);
            }
        }));
    }

    /// The earlier versions of a file, the newest first.
    pub fn versions_of(&self, path: &str) -> Vec<Version> {
        self.history_home().map(|home| versions_in(self.services.fs.as_ref(), &format!("{home}/{}", folder_of(path)))).unwrap_or_default()
    }

    /// Lists the versions of `path`, or of the active file, to choose from.
    pub fn open_local_history(&mut self, path: Option<String>) -> Result<(), String> {
        let active = || self.editors.active_document().and_then(|document| document.path.clone());
        let path = path.or_else(active).ok_or("no file is open")?;

        if self.history_home().is_none() {
            return Err("Local history is switched off in the settings".to_string());
        }

        if self.versions_of(&path).is_empty() {
            return Err(format!("{} has no earlier version yet: one is kept whenever the file changes", file_name_of(&path)));
        }

        self.editors.versions.path = Some(path);
        crate::commands::open_popup(self, PopupMode::LocalHistory);
        Ok(())
    }

    fn version_label(&self, version: &Version) -> String {
        age(self.services.clock.now_ms().saturating_sub(version.until_ms))
    }

    pub(crate) fn local_history_items(&self, query: &str) -> Vec<PopupItem> {
        let versions = self.editors.versions.path.as_ref().map(|path| self.versions_of(path)).unwrap_or_default();
        let item = |version: Version| PopupItem {
            label: self.version_label(&version),
            detail: version.reason.title().to_string(),
            action: PopupAction::Version(version.stored),
        };
        let matches = |item: &PopupItem| aide_workspace::fuzzy_score(query, &format!("{} {}", item.label, item.detail)).is_some();
        versions.into_iter().map(item).filter(matches).collect()
    }

    /// Shows a version beside the file as it is now.
    pub(crate) fn compare_version(&mut self, stored: &str) -> Result<(), String> {
        let path = self.editors.versions.path.clone().ok_or("no file is chosen")?;
        let version = self.versions_of(&path).into_iter().find(|version| version.stored == stored).ok_or("that version is gone")?;
        let name = format!("{} ({}, {})", file_name_of(&path), self.version_label(&version), version.reason.title());
        self.compare(Side::Version { stored: version.stored, name }, Side::File(path));
        Ok(())
    }

    /// Gives a file the text of a version, as one edit that Undo takes
    /// back; it is not saved.
    pub fn restore_version(&mut self, path: &str, stored: &str) -> Result<(), String> {
        let (text, _) = self.read_file(stored).map_err(|_| "that version is gone")?;
        let index = self.open_file(path).map_err(|error| error.to_string())?;
        let current = self.editors.document(index).map(|document| document.buffer().text()).unwrap_or_default();
        let edit = smallest_edit(&current, &text.replace("\r\n", "\n"));
        self.apply_edits_to_tab(index, vec![edit]).map_err(|error| error.to_string())?;
        self.hide_compare();
        self.set_status("Brought the earlier version back; save to keep it, Undo to go back");
        Ok(())
    }

    /// Restores the version that the Compare page shows.
    pub fn restore_compared(&mut self) -> Result<(), String> {
        let compared = self.editors.compare.compared.as_ref();
        let sides = compared.map(|compared| (compared.left.clone(), compared.right.clone()));

        match sides {
            Some((Side::Version { stored, .. }, Side::File(path)) | (Side::File(path), Side::Version { stored, .. })) => self.restore_version(&path, &stored),
            _ => Err("the Compare page shows no earlier version; use Local History first".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.txt", "one\n").with_file("/w/b.txt", "bee\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide
    }

    fn texts(ide: &Ide, path: &str) -> Vec<(String, Reason)> {
        ide.versions_of(path).iter().map(|version| (ide.services.fs.read_to_string(&version.stored).unwrap(), version.reason)).collect()
    }

    #[test]
    fn saving_keeps_the_text_before_and_restoring_can_be_undone() {
        let mut ide = ide();
        assert!(ide.open_local_history(None).unwrap_err().contains("no earlier version"));
        ide.edit(EditorAction::Insert("new ".into()));
        ide.save_tab(0).unwrap();
        ide.save_tab(0).unwrap();
        assert_eq!(texts(&ide, "/w/a.txt"), [("one\n".to_string(), Reason::Saved)]);
        ide.open_local_history(None).unwrap();
        assert_eq!(ide.popup.as_ref().unwrap().items[0].detail, "before it was saved");
        ide.choose_popup_item();
        ide.tick();
        let found = &ide.editors.compare.compared.as_ref().unwrap().found;
        assert_eq!((found.added, found.removed), (1, 1));
        ide.restore_compared().unwrap();
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "one\n");
        assert!(!ide.editors.compare.shown);
        ide.edit(EditorAction::Undo);
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "new one\n");
    }

    #[test]
    fn what_agents_and_other_programs_write_over_is_kept() {
        let mut ide = ide();
        ide.agent_write("/w/b.txt", "changed\n").unwrap();
        assert_eq!(texts(&ide, "/w/b.txt"), [("bee\n".to_string(), Reason::Agent)]);
        ide.agent_write("/w/a.txt", "two\n").unwrap();
        assert_eq!(texts(&ide, "/w/a.txt"), [("one\n".to_string(), Reason::Agent)]);
        ide.services.fs.write("/w/a.txt", b"three, from elsewhere\n").unwrap();
        ide.check_disk();
        assert_eq!(texts(&ide, "/w/a.txt")[0], ("two\n".to_string(), Reason::Outside));
    }

    #[test]
    fn texts_that_lived_shortly_and_the_oldest_are_dropped() {
        let fs = MemoryFs::new();
        let times = |fs: &MemoryFs| versions_in(fs, "/h/a").iter().map(|version| version.until_ms).collect::<Vec<_>>();
        store(&fs, "/h/a", b"1", (100_000, Reason::Saved));
        store(&fs, "/h/a", b"2", (110_000, Reason::Saved));
        store(&fs, "/h/a", b"3", (111_000, Reason::Agent));
        store(&fs, "/h/a", b"3", (900_000, Reason::Agent));
        assert_eq!(times(&fs), [111_000, 100_000]);

        for step in 1..80 {
            store(&fs, "/h/a", format!("text {step}").as_bytes(), (step * 1_000_000, Reason::Saved));
        }

        let kept = times(&fs);
        assert_eq!((kept.len(), kept[0], kept[MAX_VERSIONS - 1]), (MAX_VERSIONS, 79_000_000, 30_000_000));
        store(&fs, "/h/old", b"x", (1, Reason::Saved));
        tidy(&fs, "/h", 50_000_000 + 30 * DAY_MS, 30);
        assert_eq!(times(&fs).last(), Some(&50_000_000));
        assert_eq!(fs.read_dir("/h").unwrap(), ["a"]);
    }

    #[test]
    fn it_can_be_switched_off_and_names_tell_files_apart() {
        let mut ide = ide();
        ide.settings.user.local_history.enabled = Some(false);
        ide.agent_write("/w/b.txt", "changed\n").unwrap();
        assert!(ide.versions_of("/w/b.txt").is_empty() && ide.open_local_history(None).unwrap_err().contains("switched off"));
        assert_ne!(folder_of("/w/a.txt"), folder_of("/v/a.txt"));
        assert_eq!(
            (age(59_000), age(60_000), age(7_200_000), age(3 * DAY_MS)),
            ("just now".into(), "1 minute ago".into(), "2 hours ago".into(), "3 days ago".into())
        );
    }
}
