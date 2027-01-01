//! Keeps the Project tree as the disk is: files and folders other
//! programs add, delete or rename show up without asking. Another thread
//! looks at the folders, and only when it has the time (see
//! [`TreeWatch::rest_after`]).

use crate::ide::Ide;
use aide_workspace::{is_project_marker, Disk, FileIndex, FileSystem, FolderWatch, KnownProject, Look};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{channel, Receiver, Sender};

/// The least time between two looks.
const LOOK_EVERY_MS: u64 = 2000;
/// A look is followed by a rest this many times as long, so a project
/// with thousands of folders costs a fiftieth of one core at most.
const REST_FACTOR: u64 = 50;
/// How much longer the rests are while another program is in front.
const AWAY_FACTOR: u64 = 5;

/// A finished look.
struct Round {
    /// The state of the index the look was compared with.
    generation: u64,
    look: Look,
    /// The folders as they were, in case the look came too late.
    before: FolderWatch,
    /// See [`stamp_of`].
    projects: u64,
    took_ms: u64,
}

/// The names and times of the files that tell what the projects are:
/// another number means that one of them came, changed or went.
fn stamp_of<'a>(fs: &dyn FileSystem, files: impl Iterator<Item = &'a str>) -> u64 {
    let mut hasher = DefaultHasher::new();

    for file in files.filter(|file| is_project_marker(file)) {
        (file, fs.stat(file).map(|stat| stat.modified_ms).ok()).hash(&mut hasher);
    }

    hasher.finish()
}

pub(crate) struct TreeWatch {
    folders: FolderWatch,
    /// The project files as the last look saw them.
    projects: Option<u64>,
    /// A look is under way.
    looking: bool,
    /// When the next look is due.
    next_ms: u64,
    /// Another program is in front.
    away: bool,
    inbox: Receiver<Round>,
    outbox: Sender<Round>,
}

impl Default for TreeWatch {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { folders: FolderWatch::default(), projects: None, looking: false, next_ms: 0, away: false, inbox, outbox }
    }
}

impl TreeWatch {
    /// The window came to the front, or left it.
    pub(crate) fn in_front(&mut self, focused: bool) {
        self.away = !focused;

        if focused {
            self.look_soon();
        }
    }

    /// Another program is in front.
    pub(crate) fn is_away(&self) -> bool {
        self.away
    }

    /// Something is worth a look before the rest is over.
    pub(crate) fn look_soon(&mut self) {
        self.next_ms = 0;
    }

    fn rest_after(&self, took_ms: u64) -> u64 {
        let rest = (took_ms * REST_FACTOR).max(LOOK_EVERY_MS);

        if self.away {
            rest * AWAY_FACTOR
        } else {
            rest
        }
    }
}

impl Ide {
    /// Another program was used, which may have written files.
    pub(crate) fn back_from_elsewhere(&mut self) {
        self.check_disk();

        if self.vcs.root.is_some() {
            self.vcs_refresh();
        }
    }

    /// Takes in what the last look found and starts the next when due.
    pub(crate) fn watch_tree(&mut self) {
        while let Ok(round) = self.os.tree_watch.inbox.try_recv() {
            self.finish_look(round);
        }

        if !self.os.tree_watch.looking && self.services.clock.now_ms() >= self.os.tree_watch.next_ms {
            self.start_look();
        }
    }

    fn start_look(&mut self) {
        let Some(workspace) = &self.workspace else {
            return;
        };
        let (root, paths, generation) = (workspace.root.clone(), workspace.index.snapshot(), workspace.index.generation());
        let (fs, scanner, clock) = (self.services.fs.clone(), self.services.scanner.clone(), self.services.clock.clone());
        let kinds = self.kinds_to_follow();
        let watch = &mut self.os.tree_watch;
        watch.looking = true;
        let (before, outbox, waker) = (std::mem::take(&mut watch.folders), watch.outbox.clone(), self.waker.clone());

        self.services.background.spawn(Box::new(move || {
            let started = clock.now_ms();
            let look = before.look(Disk { fs: fs.as_ref(), scanner: scanner.as_ref() }, KnownProject { root: &root, paths: &paths }, &kinds);
            let projects = match &look.index {
                Some(index) => stamp_of(fs.as_ref(), index.files()),
                None => stamp_of(fs.as_ref(), paths.files()),
            };
            // Given back first: the index may change without a copy.
            drop(paths);
            let news = look.index.is_some() || !look.touched.is_empty();
            let _ = outbox.send(Round { generation, look, before, projects, took_ms: clock.now_ms().saturating_sub(started) });

            if news {
                waker();
            }
        }));
    }

    fn finish_look(&mut self, round: Round) {
        let is_current = self.workspace.as_ref().is_some_and(|workspace| workspace.index.generation() == round.generation);
        let now = self.services.clock.now_ms();
        let watch = &mut self.os.tree_watch;
        watch.looking = false;
        watch.next_ms = now + watch.rest_after(round.took_ms);

        if !is_current && round.look.index.is_some() {
            // AIDE changed the files itself meanwhile: compare again.
            watch.folders = round.before;
            watch.next_ms = now;
            return;
        }

        watch.folders = round.look.folders;
        let before = watch.projects.replace(round.projects);
        let mut is_new = before.is_some_and(|before| before != round.projects);
        self.tell_servers(&round.look.touched);

        if let Some(index) = round.look.index {
            let markers =
                |ide: &Ide| ide.workspace.as_ref().map(|workspace| workspace.index.project_markers().iter().map(|path| path.to_string()).collect::<Vec<_>>());
            let before = markers(self);
            self.take_index(index);
            is_new |= markers(self) != before;
        }

        if is_new {
            self.discover_run_configs();
        }
    }

    /// Shows the files of `index` in the tree, which keeps its open
    /// folders and its selection.
    pub(crate) fn take_index(&mut self, index: FileIndex) {
        let Some(workspace) = self.workspace.as_mut() else {
            return;
        };
        self.tree.keep_existing(|path| path == workspace.root || index.contains(path));
        workspace.index = index;
        self.vcs_refresh();
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, ManualClock};
    use aide_ui::InputEvent;
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide() -> (Ide, Arc<ManualClock>) {
        let fs = MemoryFs::new().with_file("/w/a.rs", "").with_file("/w/src/b.rs", "").with_file("/w/doc/c.md", "");
        let clock = Arc::new(ManualClock::default());
        let mut services = test_services(fs);
        services.clock = clock.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.tree.expand("/w/src");
        settle(&mut ide);
        (ide, clock)
    }

    /// One tick starts the look, the next takes in what it found.
    fn settle(ide: &mut Ide) {
        ide.tick();
        ide.tick();
    }

    fn rows(ide: &Ide) -> Vec<String> {
        ide.tree.rows(&ide.workspace.as_ref().unwrap().index).iter().map(|row| row.name.clone()).collect()
    }

    #[test]
    fn files_of_other_programs_show_up_by_themselves() {
        let (mut ide, clock) = ide();
        ide.tree.selected = Some("/w/src/b.rs".into());
        ide.services.fs.write("/w/src/new.rs", b"").unwrap();
        ide.services.fs.remove("/w/doc").unwrap();
        settle(&mut ide);
        assert_eq!(rows(&ide), ["w", "doc", "src", "b.rs", "a.rs"], "not looked at all the time");
        clock.advance_ms(LOOK_EVERY_MS);
        ide.take_redraw();
        settle(&mut ide);
        assert_eq!(rows(&ide), ["w", "src", "b.rs", "new.rs", "a.rs"]);
        assert!(ide.take_redraw() && ide.tree.selected.as_deref() == Some("/w/src/b.rs"));
    }

    #[test]
    fn what_can_be_run_follows_the_project_files() {
        let (mut ide, clock) = ide();
        ide.services.processes = Arc::new(aide_process::MockProcessHost::new().installed("npm"));
        let names = |ide: &Ide| ide.run.configs.iter().map(|config| config.name.clone()).collect::<Vec<_>>();
        let write = |ide: &mut Ide, scripts: &str| {
            ide.services.fs.write("/w/package.json", format!("{{ \"scripts\": {{ {scripts} }} }}").as_bytes()).unwrap();
            clock.advance_ms(LOOK_EVERY_MS);
            settle(ide);
            ide.tick();
        };
        write(&mut ide, "\"dev\": \"vite\"");
        assert_eq!(names(&ide), ["npm run dev"]);
        write(&mut ide, "\"dev\": \"vite\", \"build\": \"vite build\"");
        assert_eq!(names(&ide), ["npm run dev", "npm run build"]);
    }

    #[test]
    fn coming_back_to_the_window_looks_at_once_and_other_windows_wait_longer() {
        let (mut ide, clock) = ide();
        ide.handle_input(InputEvent::Focus(false));
        clock.advance_ms(LOOK_EVERY_MS);
        settle(&mut ide);
        ide.services.fs.write("/w/late.rs", b"").unwrap();
        clock.advance_ms(LOOK_EVERY_MS);
        settle(&mut ide);
        assert!(!rows(&ide).contains(&"late.rs".to_string()));
        ide.handle_input(InputEvent::Focus(true));
        settle(&mut ide);
        assert!(rows(&ide).contains(&"late.rs".to_string()));
    }

    #[test]
    fn a_look_that_came_too_late_is_repeated() {
        let (mut ide, clock) = ide();
        ide.services.fs.write("/w/theirs.rs", b"").unwrap();
        clock.advance_ms(LOOK_EVERY_MS);
        ide.tick();
        ide.tree.selected = Some("/w".into());
        ide.create_in_tree("mine.rs", false).unwrap();
        settle(&mut ide);
        ide.tick();
        assert!(["mine.rs", "theirs.rs"].iter().all(|name| rows(&ide).contains(&name.to_string())), "{:?}", rows(&ide));
    }

    #[test]
    fn large_projects_are_looked_at_less_often() {
        let mut watch = TreeWatch::default();
        assert_eq!((watch.rest_after(5), watch.rest_after(150)), (LOOK_EVERY_MS, 7500));
        watch.in_front(false);
        assert_eq!(watch.rest_after(5), LOOK_EVERY_MS * AWAY_FACTOR);
    }
}
