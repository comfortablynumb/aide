//! Tells the language servers about files that changed on disk while no
//! tab showed them: by an agent, Git, a generator or the Project tree.
//! [`crate::tree_watch`] notices the changes.

use crate::cpp_build::CLANGD;
use crate::ide::Ide;
use aide_lsp::{AfterTouch, FilesOnDisk};
use aide_workspace::Touched;
use std::collections::VecDeque;

/// The compiler runs over the project once its files have been left alone
/// for this long: an agent or a checkout writes many, one after the other.
const CALM_MS: u64 = 3000;
/// The most files handed over one by one. After more, as from a checkout,
/// the server starts again and reads what changed by itself.
const MAX_REREAD: usize = 24;

/// What the servers still need after files changed on disk.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    /// When the compiler is asked to look at the project again.
    check_at: Option<u64>,
    /// Files clangd reads for its index, one after the other.
    reread: VecDeque<String>,
}

impl Ide {
    /// Extensions of the files that the running servers read.
    pub(crate) fn kinds_to_follow(&self) -> Vec<String> {
        let mut kinds: Vec<String> = self.lsp.listening().iter().flat_map(|command| self.kinds_read_by(command)).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// Passes news from the disk on, to each server those it reads.
    pub(crate) fn tell_servers(&mut self, touched: &Touched) {
        if touched.is_empty() {
            return;
        }

        for command in self.lsp.listening() {
            let news = touched.of_kinds(&self.kinds_read_by(&command));
            let files = FilesOnDisk { created: &news.created, changed: &news.changed, deleted: &news.deleted };
            let after = self.lsp.server_of(&command).filter(|_| !news.is_empty()).map(|server| server.files_touched(files));
            let unseen = news.into_files().into_iter().filter(|file| self.editors.find_path(file).is_none());

            match after {
                Some(AfterTouch::Reread) => self.reread_later(unseen.collect()),
                Some(AfterTouch::Check) if unseen.count() > 0 => self.check_when_calm(),
                _ => {}
            }
        }
    }

    /// Has the compiler look at the project again, soon.
    pub(crate) fn check_when_calm(&mut self) {
        self.lsp.followed.check_at = Some(self.services.clock.now_ms() + CALM_MS);
    }

    fn reread_later(&mut self, files: Vec<String>) {
        let queue = &mut self.lsp.followed.reread;
        queue.retain(|file| !files.contains(file));
        queue.extend(files);

        if queue.len() > MAX_REREAD {
            queue.clear();
            self.restart_server(CLANGD);
        }
    }

    /// Does what the servers still need, when the time has come.
    pub(crate) fn followed_tick(&mut self) {
        let is_due = self.lsp.followed.check_at.is_some_and(|at| at <= self.services.clock.now_ms());

        // Nobody looks at the problems meanwhile, and an agent at work
        // needs the build directory for itself.
        if is_due && !self.os.tree_watch.is_away() && !self.agent.is_busy() {
            self.lsp.followed.check_at = None;

            for command in self.lsp.listening() {
                self.lsp.server_of(&command).into_iter().for_each(|server| server.check());
            }
        }

        self.reread_next();
    }

    fn reread_next(&mut self) {
        if self.lsp.followed.reread.is_empty() || self.lsp.server_of(CLANGD).is_none_or(|server| !server.is_ready() || server.is_rereading()) {
            return;
        }

        let Some(path) = self.lsp.followed.reread.pop_front() else {
            return;
        };
        let language = self.language_of(&path).map(|config| config.name().to_string());
        let Some(spec) = language.and_then(|language| self.server_spec(&language)) else {
            return;
        };
        // A deleted file is handed over empty: nothing is left in it.
        let text = self.services.fs.read_to_string(&path).unwrap_or_default();

        if let Some(server) = self.lsp.server_of(CLANGD) {
            server.reread(&path, &spec.language_id, &text);
        }
    }

    /// Takes a file into the index that AIDE itself wrote.
    pub(crate) fn add_to_index(&mut self, path: &str) {
        if let Some(workspace) = &mut self.workspace {
            workspace.index.insert(path, false);
        }

        self.os.tree_watch.look_soon();
    }

    /// Takes a file or folder out of the index that AIDE itself deleted
    /// or moved away.
    pub(crate) fn drop_from_index(&mut self, path: &str) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        let inside = format!("{path}/");
        let deleted = workspace.index.files().filter(|file| *file == path || file.starts_with(&inside)).map(str::to_string).collect();
        workspace.index.remove(path);
        self.tell_servers(&Touched { deleted, ..Touched::default() });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::services::{test_services_with, ManualClock};
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const HEADER: &str = "Content-Length: ";

    /// A server that answered the handshake and then listens.
    pub(crate) fn server(name: &str) -> MockRun {
        server_with(name, json!({}))
    }

    /// The same for one that can do more.
    pub(crate) fn server_with(name: &str, capabilities: Value) -> MockRun {
        let hello = json!({ "jsonrpc": "2.0", "id": 1, "result": { "capabilities": capabilities, "serverInfo": { "name": name } } }).to_string();
        MockRun { stdout: format!("{HEADER}{}\r\n\r\n{hello}", hello.len()), lasts: true, ..MockRun::default() }
    }

    pub(crate) struct Project {
        pub ide: Ide,
        pub clock: Arc<ManualClock>,
        pub host: Arc<MockProcessHost>,
    }

    impl Project {
        /// A project with one open file, whose server is ready.
        pub(crate) fn new(program: &str, files: &[&str]) -> Self {
            let fs = files.iter().fold(MemoryFs::new(), |fs, file| fs.with_file(file, ""));
            let mut project = Self::open(fs, MockProcessHost::new().installed(program).on(program, server(program)), files[0]);
            project.until_ready();
            project.look();
            project
        }

        /// The project at `/w` with the file at `path` open.
        pub(crate) fn open(fs: MemoryFs, host: MockProcessHost, path: &str) -> Self {
            let (host, clock) = (Arc::new(host), Arc::new(ManualClock::default()));
            let mut services = test_services_with(fs, MockProcessHost::new());
            (services.processes, services.clock) = (host.clone(), clock.clone());
            let mut ide = Ide::new(services);
            ide.open_folder("/w").unwrap();
            ide.open_file(path).unwrap();
            Self { ide, clock, host }
        }

        pub(crate) fn until_ready(&mut self) {
            self.until("the handshake", |project| project.ide.lsp.status().iter().any(|(_, ready)| *ready));
        }

        /// The reader of the server's output is a thread of its own.
        pub(crate) fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
            let end = Instant::now() + Duration::from_secs(5);

            while !done(self) {
                assert!(Instant::now() < end, "waited in vain for {what}");
                self.ide.tick();
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        pub(crate) fn look(&mut self) {
            self.clock.advance_ms(60_000);
            self.ide.tick();
            self.ide.tick();
        }

        /// What the server was told with `method` so far.
        pub(crate) fn told(&self, method: &str) -> Vec<Value> {
            let input = self.host.input_of(0);
            let messages = input.split(HEADER).filter_map(|message| serde_json::from_str::<Value>(message.split_once("\r\n\r\n")?.1).ok());
            messages.filter(|message| message["method"] == method).map(|message| message["params"].clone()).collect()
        }

        /// The first it is told with `method`. What writes to the server is
        /// a thread of its own too, and the scripted one does not wait to
        /// hear something before it answers.
        pub(crate) fn first_told(&mut self, method: &str) -> Value {
            self.until(method, |project| !project.told(method).is_empty());
            self.told(method).remove(0)
        }

        /// Names and kinds of change the server heard of, once it did.
        fn changes(&mut self, count: usize) -> Vec<(String, u64)> {
            const METHOD: &str = "workspace/didChangeWatchedFiles";
            self.until("the news", |project| project.told(METHOD).len() == count);
            let news = self.told(METHOD).pop().unwrap_or_default();
            let change = |change: &Value| {
                (change["uri"].as_str().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_string(), change["type"].as_u64().unwrap_or(0))
            };
            let mut changes: Vec<_> = news["changes"].as_array().into_iter().flatten().map(change).collect();
            changes.sort();
            changes
        }
    }

    #[test]
    fn a_server_hears_about_files_no_tab_shows() {
        let mut project = Project::new("gopls", &["/w/main.go", "/w/greet.go", "/w/go.mod", "/w/notes.txt"]);
        assert_eq!(project.ide.kinds_to_follow(), ["go", "mod", "sum", "work"]);
        let fs = project.ide.services.fs.clone();
        ["greet.go", "go.mod", "notes.txt", "main.go"].iter().for_each(|name| fs.write(&format!("/w/{name}"), b"x").unwrap());
        project.look();
        assert_eq!(project.changes(1), [("go.mod".to_string(), 2), ("greet.go".into(), 2)]);
        fs.rename("/w/greet.go", "/w/hello.go").unwrap();
        project.look();
        assert_eq!(project.changes(2), [("greet.go".to_string(), 3), ("hello.go".into(), 1)]);
    }

    #[test]
    fn a_server_hears_at_once_about_files_deleted_in_the_tree() {
        let mut project = Project::new("gopls", &["/w/main.go", "/w/old/a.go", "/w/old/b.go", "/w/old/c.txt"]);
        project.ide.services.fs.remove("/w/old").unwrap();
        project.ide.drop_from_index("/w/old");
        assert_eq!(project.changes(1).len(), 2);
        project.look();
        assert_eq!(project.changes(1).len(), 2, "told once");
    }

    #[test]
    fn clangd_reads_headers_again_and_then_file_after_file() {
        let mut project = Project::new("clangd", &["/w/main.c", "/w/lib.h", "/w/lib.c"]);
        let fs = project.ide.services.fs.clone();
        fs.write("/w/lib.h", b"int one(void);").unwrap();
        fs.write("/w/lib.c", b"int one(void) { return 1; }").unwrap();
        project.look();
        project.until("the news", |project| project.told("textDocument/didOpen").len() == 2);
        assert_eq!(project.told("textDocument/didSave").len(), 1);
        assert!(project.told("workspace/didChangeWatchedFiles").is_empty());
        assert_eq!(project.ide.lsp.followed.reread.len(), 1, "the other one waits for its turn");
    }

    #[test]
    fn clangd_starts_again_after_a_checkout() {
        let files: Vec<String> = (0..=MAX_REREAD).map(|number| format!("/w/src/{number}.c")).collect();
        let mut project = Project::new("clangd", &std::iter::once("/w/main.c").chain(files.iter().map(String::as_str)).collect::<Vec<_>>());
        files.iter().for_each(|file| project.ide.services.fs.write(file, b"int x;").unwrap());
        project.look();
        assert_eq!(project.host.displayed_runs().len(), 2);
        assert!(project.ide.lsp.followed.reread.is_empty());
    }

    #[test]
    fn the_rust_compiler_looks_again_once_the_files_are_calm() {
        const CHECK: &str = "rust-analyzer/runFlycheck";
        let mut project = Project::new("rust-analyzer", &["/w/a.rs", "/w/b.rs"]);
        let fs = project.ide.services.fs.clone();
        fs.write("/w/a.rs", b"// saved by a tab").unwrap();
        project.look();
        assert_eq!(project.ide.lsp.followed.check_at, None, "the server checks what a tab saves by itself");
        fs.write("/w/b.rs", b"// written by an agent").unwrap();
        project.look();
        project.ide.os.tree_watch.in_front(false);
        project.clock.advance_ms(CALM_MS);
        project.ide.tick();
        assert!(project.ide.lsp.followed.check_at.is_some(), "nobody is looking");
        project.ide.os.tree_watch.in_front(true);
        project.ide.tick();
        project.until("the check", |project| project.told(CHECK).len() == 1);
        project.ide.reload_tab(0);
        assert!(project.ide.lsp.followed.check_at.is_some(), "a tab took over what somebody else wrote");
    }
}
