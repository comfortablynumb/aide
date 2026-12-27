//! Unsaved text survives a crash: what is typed is written to a folder
//! of the user once typing pauses, and taken away when it is saved or
//! given up. What is still there at the next start comes back.

use crate::ide::Ide;
use crate::tabs::DocId;
use crate::util::{count_of, smallest_edit};
use aide_workspace::file_name_of;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Folder below that of the user.
const FOLDER: &str = "unsaved";
/// Written after a pause of this length, and at the latest after this
/// time of typing without one.
const PAUSE_MS: u64 = 1000;
const LONGEST_MS: u64 = 10_000;
/// Larger files are not kept: writing them would be felt.
const LARGEST: usize = 4 * 1024 * 1024;

/// The first line of a kept file; the text follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Header {
    /// `None`: a file without a name yet.
    path: Option<String>,
    /// The folder that was open.
    project: Option<String>,
    /// The instance that wrote it.
    pid: u32,
}

#[derive(Debug, Default)]
struct Kept {
    /// The version of the text that is on disk.
    written: Option<u64>,
    /// The version seen last, since when, and since when something is
    /// not written.
    seen: u64,
    changed_ms: u64,
    waiting_ms: u64,
}

impl Kept {
    fn due(&self) -> Option<u64> {
        (self.written != Some(self.seen)).then(|| (self.changed_ms + PAUSE_MS).min(self.waiting_ms + LONGEST_MS))
    }

    /// Notes the version of the text now.
    fn note(&mut self, version: u64, now: u64) {
        if self.due().is_none() && self.written != Some(version) {
            self.waiting_ms = now;
        }

        if self.seen != version {
            (self.seen, self.changed_ms) = (version, now);
        }
    }
}

/// The unsaved documents.
#[derive(Debug, Default)]
pub struct Recovery {
    kept: BTreeMap<DocId, Kept>,
}

fn parse(text: &str) -> Option<(Header, &str)> {
    let (head, text) = text.split_once('\n')?;
    Some((serde_json::from_str(head).ok()?, text))
}

impl Ide {
    fn recovery_home(&self) -> Option<String> {
        self.services.user_dir.as_ref().map(|dir| format!("{dir}/{FOLDER}"))
    }

    fn recovery_file(&self, doc: DocId) -> Option<String> {
        Some(format!("{}/{}-{doc}", self.recovery_home()?, self.services.system.pid()))
    }

    fn project(&self) -> Option<String> {
        self.workspace.as_ref().map(|workspace| workspace.root.clone())
    }

    /// Writes what changed and was left alone, and removes what is saved
    /// or closed.
    pub(crate) fn recovery_tick(&mut self) {
        let now = self.services.clock.now_ms();
        let recovery = &mut self.editors.recovery;
        let dirty = |document: &aide_editor::Document| document.buffer().is_dirty() && !document.is_picture() && document.rope().len_bytes() <= LARGEST;
        let gone: Vec<DocId> = recovery.kept.keys().copied().filter(|doc| !self.editors.documents.get(doc).is_some_and(dirty)).collect();

        for (doc, document) in self.editors.documents.iter().filter(|(_, document)| dirty(document)) {
            recovery.kept.entry(*doc).or_default().note(document.buffer().version(), now);
        }

        let due: Vec<DocId> = recovery.kept.iter().filter(|(_, kept)| kept.due().is_some_and(|due| due <= now)).map(|(doc, _)| *doc).collect();
        gone.into_iter().for_each(|doc| self.forget_unsaved(doc));
        due.into_iter().for_each(|doc| self.keep_unsaved(doc));
    }

    pub(crate) fn recovery_wait(&self) -> Option<u64> {
        let due = self.editors.recovery.kept.values().filter_map(Kept::due).min()?;
        Some(due.saturating_sub(self.services.clock.now_ms()))
    }

    fn keep_unsaved(&mut self, doc: DocId) {
        let (Some(home), Some(file), Some(document)) = (self.recovery_home(), self.recovery_file(doc), self.editors.documents.get(&doc)) else {
            return;
        };
        let (version, pid) = (document.buffer().version(), self.services.system.pid());
        let header = Header { path: document.path.clone(), project: self.project(), pid };
        let text = format!("{}\n{}", serde_json::to_string(&header).unwrap_or_default(), document.rope());
        let fs = &self.services.fs;
        // A failure is not reported: there is nothing to do about it, and
        // it would come again after every pause.
        let _ = fs.create_dir_all(&home).and_then(|()| fs.write(&file, text.as_bytes()));
        let kept = self.editors.recovery.kept.entry(doc).or_default();
        (kept.written, kept.seen) = (Some(version), version);
    }

    fn forget_unsaved(&mut self, doc: DocId) {
        let written = self.editors.recovery.kept.remove(&doc).is_some_and(|kept| kept.written.is_some());

        if let Some(file) = self.recovery_file(doc).filter(|_| written) {
            let _ = self.services.fs.remove(&file);
        }
    }

    /// The program ends as it should: nothing is left to bring back.
    pub(crate) fn forget_all_unsaved(&mut self) {
        let kept: Vec<DocId> = self.editors.recovery.kept.keys().copied().collect();
        kept.into_iter().for_each(|doc| self.forget_unsaved(doc));
    }

    /// Whether the instance that wrote something still runs.
    fn is_alive(&self, pid: u32) -> bool {
        let system = &self.services.system;
        pid == system.pid() || system.processes().iter().any(|process| process.pid == pid && process.name.to_lowercase().contains("aide"))
    }

    /// Brings back what an instance that ended badly had not saved, of
    /// the open project or, without one, of no project.
    pub(crate) fn restore_unsaved(&mut self) {
        let Some(home) = self.recovery_home() else {
            return;
        };
        let (project, active) = (self.project(), self.editors.active);
        let mut names = Vec::new();

        for file in self.services.fs.read_dir(&home).unwrap_or_default() {
            let file = format!("{home}/{file}");
            let Ok(stored) = self.services.fs.read_to_string(&file) else {
                continue;
            };
            let Some((header, text)) = parse(&stored).filter(|(header, _)| header.project == project && !self.is_alive(header.pid)) else {
                continue;
            };

            if let Some(doc) = self.bring_back(&header, text) {
                names.push(header.path.as_deref().map_or("untitled", file_name_of).to_string());
                // First the copy of this instance, then the old one goes.
                self.keep_unsaved(doc);
            }

            let _ = self.services.fs.remove(&file);
        }

        if !names.is_empty() {
            self.editors.active = active.or(self.editors.active);
            let what = count_of(names.len(), "file", "s");
            self.set_status(format!("Brought back what was not saved in {what}: {}. Compare With Saved shows the changes", names.join(", ")));
        }
    }

    /// Puts the text into its tab, where it can be undone. `None` when
    /// the file has that text already.
    fn bring_back(&mut self, header: &Header, text: &str) -> Option<DocId> {
        let opened = header.path.as_deref().and_then(|path| self.open_file(path).ok());
        let index = match opened {
            Some(index) => index,
            None => {
                self.new_untitled();
                self.editors.active?
            }
        };
        let old = self.editors.document(index)?.rope().to_string();

        if old == text {
            return None;
        }

        self.apply_edits_to_tab(index, vec![smallest_edit(&old, text)]).ok()?;
        self.editors.tabs.get(index).map(|tab| tab.doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, ManualClock, TestSystem};
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide() -> (Ide, Arc<ManualClock>) {
        let clock = Arc::new(ManualClock::default());
        let mut services = test_services(MemoryFs::new().with_file("/w/a.rs", "one\n").with_file("/w/b.rs", "two\n"));
        services.clock = clock.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        (ide, clock)
    }

    fn kept(ide: &Ide) -> usize {
        ide.services.fs.read_dir("/user/unsaved").unwrap_or_default().len()
    }

    #[test]
    fn typed_text_is_kept_after_a_pause_until_it_is_saved() {
        let (mut ide, clock) = ide();
        let index = ide.open_file("/w/a.rs").unwrap();
        ide.edit(EditorAction::Insert("x".into()));
        ide.recovery_tick();
        assert_eq!((kept(&ide), ide.recovery_wait()), (0, Some(PAUSE_MS)));
        clock.advance_ms(PAUSE_MS);
        ide.recovery_tick();
        assert_eq!((kept(&ide), ide.recovery_wait()), (1, None));
        ide.save_tab(index).unwrap();
        ide.recovery_tick();
        assert_eq!(kept(&ide), 0);
    }

    #[test]
    fn typing_without_a_pause_is_kept_too() {
        let (mut ide, clock) = ide();
        ide.open_file("/w/a.rs").unwrap();

        for _ in 0..=(LONGEST_MS / 500) {
            ide.edit(EditorAction::Insert("x".into()));
            ide.recovery_tick();
            clock.advance_ms(500);
        }

        assert_eq!(kept(&ide), 1);
        ide.forget_all_unsaved();
        assert_eq!(kept(&ide), 0, "ended as it should");
    }

    fn store(ide: &Ide, name: &str, header: (Option<&str>, Option<&str>, u32), text: &str) {
        let header = Header { path: header.0.map(str::to_string), project: header.1.map(str::to_string), pid: header.2 };
        let text = format!("{}\n{text}", serde_json::to_string(&header).unwrap());
        ide.services.fs.write(&format!("/user/unsaved/{name}"), text.as_bytes()).unwrap();
    }

    #[test]
    fn what_a_crash_left_comes_back_to_its_project() {
        let (mut ide, _) = ide();
        let running = crate::processes::ProcessInfo { pid: 50, name: "aide.exe".into(), path: String::new() };
        ide.services.system = Arc::new(TestSystem { processes: vec![running], ..Default::default() });
        store(&ide, "9-1", (Some("/w/a.rs"), Some("/w"), 9), "one\nmore\n");
        store(&ide, "9-2", (None, Some("/w"), 9), "a note");
        store(&ide, "9-3", (Some("/other/c.rs"), Some("/other"), 9), "c");
        store(&ide, "50-1", (Some("/w/b.rs"), Some("/w"), 50), "of an instance that runs");
        store(&ide, "9-4", (Some("/w/b.rs"), Some("/w"), 9), "two\n");
        ide.open_folder("/w").unwrap();
        let text = |ide: &Ide, path: &str| ide.rope_of(path).unwrap().to_string();
        assert_eq!((text(&ide, "/w/a.rs"), text(&ide, "/w/b.rs")), ("one\nmore\n".to_string(), "two\n".to_string()));
        assert!(ide.status.starts_with("Brought back what was not saved in 2 files: a.rs, untitled"), "{}", ide.status);
        assert_eq!(ide.unsaved_tabs().len(), 2);
        let left = ide.services.fs.read_dir("/user/unsaved").unwrap();
        assert!(left.contains(&"9-3".to_string()) && left.contains(&"50-1".to_string()) && !left.contains(&"9-1".to_string()));
        assert_eq!(left.iter().filter(|name| name.starts_with("1-")).count(), 2, "this instance keeps them now: {left:?}");
        assert_eq!(ide.services.fs.read_to_string("/w/a.rs").unwrap(), "one\n", "nothing is saved without being asked");
    }
}
