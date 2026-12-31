//! Build, run and test: configurations, the running session, its output,
//! and the problems and test results recognised in that output.

use crate::ide::Ide;
use aide_lang::{EntryKind, EntryPoint};
use aide_runner::{
    crash_place, discover, failed_config, own_frame, single_file_config, start_watched, test_config, Action, Discovery, OnProgram, Problem, ProblemParser,
    RunConfig, RunEvent, Session, Stream, TestOutcome, TestParser, TestResult, Toolchain,
};
use aide_text::{Selection, SelectionSet};
use aide_workspace::{normalize_path, parent_of};
use serde::Serialize;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const MAX_OUTPUT_LINES: usize = 50_000;

/// A place in a file; line and column are 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Location {
    pub path: String,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputLine {
    pub stream: Stream,
    pub text: String,
    /// Set when the line names a source position; makes it clickable.
    pub location: Option<Location>,
}

/// How the last run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub stopped: bool,
}

pub(crate) enum Message {
    Event(u64, RunEvent),
    /// The build flags of a C project were read, or could not be.
    FlagsRead(Result<Toolchain, String>),
    Discovered(Discovery),
}

pub struct RunState {
    pub configs: Vec<RunConfig>,
    /// The linters that run when a file is saved.
    pub checks: crate::check_on_save::Checks,
    pub warnings: Vec<String>,
    /// Name of the configuration the toolbar runs.
    pub selected: Option<String>,
    pub running: Option<RunConfig>,
    pub output: Vec<OutputLine>,
    pub problems: Vec<Problem>,
    pub tests: Vec<TestResult>,
    /// The test run the results belong to; running its failed tests
    /// again keeps it.
    tested: Option<RunConfig>,
    pub last_exit: Option<ExitInfo>,
    /// Counts started runs; lets waiting tools tell runs apart.
    pub generation: u64,
    /// How C and C++ projects are built.
    pub cpp: crate::cpp_build::CppBuild,
    session: Option<Session>,
    parser: ProblemParser,
    cwd: String,
    inbox: Receiver<Message>,
    pub(crate) outbox: Arc<Mutex<Sender<Message>>>,
}

impl Default for RunState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            configs: Vec::new(),
            checks: Default::default(),
            warnings: Vec::new(),
            selected: None,
            running: None,
            output: Vec::new(),
            problems: Vec::new(),
            tests: Vec::new(),
            tested: None,
            last_exit: None,
            generation: 0,
            cpp: Default::default(),
            session: None,
            parser: ProblemParser::default(),
            cwd: String::new(),
            inbox,
            outbox: Arc::new(Mutex::new(outbox)),
        }
    }
}

impl RunState {
    pub fn config(&self, name: &str) -> Option<&RunConfig> {
        self.configs.iter().find(|config| config.name == name)
    }

    /// The selected configuration, else the first runnable one.
    pub fn current(&self) -> Option<&RunConfig> {
        let selected = self.selected.as_deref().and_then(|name| self.config(name));
        selected.or_else(|| self.first(Action::Run)).or_else(|| self.configs.first())
    }

    pub fn first(&self, action: Action) -> Option<&RunConfig> {
        self.configs.iter().find(|config| config.action == action)
    }

    /// How many tests of the last run failed.
    pub fn failed_tests(&self) -> usize {
        self.tests.iter().filter(|test| test.outcome == TestOutcome::Failed).count()
    }

    /// Whether the last run ended by itself, and not well.
    pub fn has_failed(&self) -> bool {
        self.running.is_none() && self.last_exit.is_some_and(|exit| !exit.stopped && exit.code != Some(0))
    }

    pub fn send_input(&self, text: &str) -> bool {
        self.session.as_ref().is_some_and(|session| session.send_input(text))
    }

    fn push_output(&mut self, stream: Stream, text: String) {
        let problem = if stream == Stream::Info { None } else { self.parser.feed(&text) };
        let location = problem.map(|mut problem| {
            problem.path = resolve_tool_path(&self.cwd, &problem.path);
            let location = Location { path: problem.path.clone(), line: problem.line, column: problem.column };
            self.problems.push(problem);
            location
        });
        let frame =
            || own_frame(&text).or_else(|| crash_place(&text)).map(|(path, line, column)| Location { path: resolve_tool_path(&self.cwd, &path), line, column });
        let location = location.or_else(frame);

        // CTest shows the output of a failed test behind its own line.
        if let Some(result) = TestParser.feed(&text).filter(|result| self.tests.last() != Some(result)) {
            self.tests.push(result);
        }

        if self.output.len() >= MAX_OUTPUT_LINES {
            self.output.drain(..MAX_OUTPUT_LINES / 10);
        }

        self.output.push(OutputLine { stream, text, location });
    }
}

/// Makes a path printed by a tool absolute against its working directory.
pub fn resolve_tool_path(cwd: &str, path: &str) -> String {
    let path = normalize_path(path);
    let path = path.strip_prefix("./").unwrap_or(&path);
    let is_absolute = path.starts_with('/') || path.chars().nth(1) == Some(':');

    if is_absolute || cwd.is_empty() {
        return path.to_string();
    }

    format!("{cwd}/{path}")
}

impl Ide {
    /// Detects run configurations of the workspace in the background.
    pub fn discover_run_configs(&mut self) {
        let Some(workspace) = &self.workspace else {
            return;
        };
        let markers: Vec<String> = workspace.index.project_markers().iter().map(|path| path.to_string()).collect();
        let (host, fs) = (self.services.processes.clone(), self.services.fs.clone());
        let (outbox, waker) = (self.run.outbox.clone(), self.waker.clone());
        let custom = crate::run_custom::Scope::BOTH.map(|scope| self.custom_configs_text(scope));
        let (root, options) = (workspace.root.clone(), self.build_options());

        self.services.background.spawn(Box::new(move || {
            let [project, shared] = &custom;
            let discovery = aide_runner::with_layers(discover(&markers, &options, host.as_ref(), fs.as_ref()), project.as_deref(), shared.as_deref(), &root);

            if let Ok(outbox) = outbox.lock() {
                let _ = outbox.send(Message::Discovered(discovery));
            }

            waker();
        }));
    }

    /// Saves everything, then starts `config`, replacing a running one.
    /// Compilers do not create the folder of the program they write.
    fn prepare_output_folder(&mut self, config: &RunConfig) {
        let folder = config.program.as_deref().and_then(parent_of).map(str::to_string);

        if let Some(Err(error)) = folder.map(|folder| self.services.fs.create_dir_all(&folder)) {
            self.set_status(error.to_string());
        }
    }

    pub fn start_config(&mut self, config: RunConfig) {
        self.start_watched(config, None);
    }

    /// Runs a configuration; `on_program` hears when its program starts.
    pub(crate) fn start_watched(&mut self, config: RunConfig, on_program: Option<OnProgram>) {
        self.stop_run();
        self.stop_reading_flags();
        self.abandon_profile();
        self.debug.pending = None;

        if let Err(error) = crate::commands::save_all_tabs(self) {
            self.set_status(error.to_string());
        }

        self.prepare_output_folder(&config);
        let run = &mut self.run;
        run.generation += 1;
        run.output.clear();
        run.problems.clear();
        run.tests.clear();
        run.last_exit = None;

        if config.action == Action::Test && config.name != aide_runner::FAILED_TESTS {
            run.tested = Some(config.clone());
        }

        run.parser = ProblemParser::default();
        run.cwd = config.steps.first().and_then(|step| step.cwd.clone()).unwrap_or_default();
        let (outbox, waker, generation) = (run.outbox.clone(), self.waker.clone(), run.generation);
        let sink = Arc::new(move |event| {
            if let Ok(outbox) = outbox.lock() {
                let _ = outbox.send(Message::Event(generation, event));
            }

            waker();
        });
        run.session = Some(start_watched(&config, self.services.processes.clone(), sink, on_program));
        self.set_status(format!("Running {}", config.name));
        self.run.running = Some(config);
        self.panels.entry("run".into()).or_default().detached = false;
        self.dock.show("run");
        self.request_redraw();
    }

    /// The configuration that runs only the failed tests again.
    pub fn failed_tests_config(&self) -> Result<RunConfig, String> {
        let tested = self.run.tested.as_ref().ok_or("no tests have run yet")?;
        failed_config(tested, &self.run.tests, self.run.output.iter().map(|line| line.text.as_str()))
    }

    pub fn stop_run(&mut self) {
        if let Some(session) = self.run.session.take() {
            session.stop();
        }
    }

    /// Applies messages from run and discovery threads.
    pub(crate) fn drain_run_events(&mut self) {
        while let Ok(message) = self.run.inbox.try_recv() {
            match message {
                Message::Discovered(discovery) => self.apply_discovery(discovery),
                Message::FlagsRead(result) => self.flags_read(result),
                Message::Event(generation, _) if generation != self.run.generation => {}
                Message::Event(_, RunEvent::Output { stream, line }) => self.run.push_output(stream, line),
                Message::Event(_, RunEvent::Finished { code, stopped }) => self.finish_run(ExitInfo { code, stopped }),
            }

            self.request_redraw();
        }
    }

    fn apply_discovery(&mut self, discovery: Discovery) {
        self.run.configs = discovery.configs;
        self.run.warnings = discovery.warnings;
        self.run.cpp.presets = discovery.presets;
        self.refresh_flags();

        if let Some(warning) = self.run.warnings.first() {
            self.set_status(warning.clone());
        }
    }

    fn finish_run(&mut self, exit: ExitInfo) {
        let Some(config) = self.run.running.take() else {
            return;
        };
        self.run.session = None;
        self.run.last_exit = Some(exit);
        self.judge_test(&config, exit);
        let verdict = match exit {
            ExitInfo { stopped: true, .. } => "stopped".to_string(),
            ExitInfo { code: Some(0), .. } => "finished".to_string(),
            ExitInfo { code: Some(code), .. } => format!("failed with exit code {code}"),
            ExitInfo { code: None, .. } => "could not run".to_string(),
        };
        let text = format!("Process {verdict}");
        self.run.output.push(OutputLine { stream: Stream::Info, text, location: None });
        self.set_status(format!("{} {verdict}; {} problems", config.name, self.run.problems.len()));

        if config.toolchain == Toolchain::CMake {
            self.discover_run_configs();
        }

        self.profile_after_run(exit);
        self.debug_after_build(exit.code == Some(0) && !exit.stopped);
    }

    /// Catch2 and doctest name no test that passed: how the program ended
    /// tells about the one it was started for.
    fn judge_test(&mut self, config: &RunConfig, exit: ExitInfo) {
        let one = config.action == Action::Test && config.toolchain == Toolchain::CMake && config.program.is_some();
        let started = config.steps.last().map(|step| format!("> {}", step.display()));
        let has_run = self.run.output.iter().any(|line| line.stream == Stream::Info && Some(&line.text) == started.as_ref());

        if one && has_run && !exit.stopped && self.run.tests.is_empty() {
            let outcome = if exit.code == Some(0) { TestOutcome::Passed } else { TestOutcome::Failed };
            self.run.tests.push(TestResult { name: config.name.clone(), outcome });
        }
    }

    /// The first configuration of `action`, preferring the project that
    /// owns the active file.
    pub fn preferred(&self, action: Action) -> Option<RunConfig> {
        let path = self.editors.active_document().and_then(|document| document.path.clone());
        let dir = path.and_then(|path| self.owning_project(&path)).map(|(_, dir)| dir);
        let in_project = |config: &&RunConfig| config.action == action && config.steps.first().and_then(|step| step.cwd.as_ref()) == dir.as_ref();
        self.run.configs.iter().find(in_project).or_else(|| self.run.first(action)).cloned()
    }

    /// Single-file configuration built with the first compiler installed.
    pub(crate) fn single_config(&self, path: &str) -> Option<RunConfig> {
        let config = single_file_config(path)?;
        let config = aide_runner::with_installed_compiler(config, |name| self.services.processes.find_program(name).is_some());
        Some(self.with_checks(config))
    }

    /// The configuration for a gutter run marker in `path`.
    pub fn config_for_entry(&self, path: &str, entry: &EntryPoint) -> Option<RunConfig> {
        let project = self.owning_project(path);

        match (entry.kind, project) {
            (EntryKind::Test, Some((Toolchain::CMake, _))) => self.cpp_test(path, &entry.name),
            (EntryKind::Test, Some((toolchain, dir))) => {
                let dir = if toolchain == Toolchain::Go { parent_of(path).unwrap_or(&dir).to_string() } else { dir };
                test_config(toolchain, &dir, &entry.name)
            }
            (EntryKind::Main, Some(_)) => self
                .run
                .configs
                .iter()
                .find(|config| config.source.as_deref().is_some_and(|source| path == source || parent_of(path) == Some(source)))
                .cloned()
                .or_else(|| self.single_config(path)),
            (EntryKind::Main, None) => self.single_config(path),
            (EntryKind::Test, None) => None,
        }
    }

    /// Toolchain and directory of the nearest project marker above `path`.
    pub(crate) fn owning_project(&self, path: &str) -> Option<(Toolchain, String)> {
        let workspace = self.workspace.as_ref()?;
        let markers = workspace.index.project_markers();
        let mut dir = parent_of(path);

        while let Some(current) = dir {
            for (marker, toolchain) in [("Cargo.toml", Toolchain::Cargo), ("go.mod", Toolchain::Go), ("CMakeLists.txt", Toolchain::CMake)] {
                if markers.iter().any(|path| *path == format!("{current}/{marker}")) {
                    // A folder of a CMake project may have a file of its own.
                    if toolchain == Toolchain::CMake {
                        return self.cpp_project(path);
                    }

                    return Some((toolchain, current.to_string()));
                }
            }

            dir = parent_of(current);
        }

        None
    }

    /// Opens a file and puts the caret at a 1-based position.
    pub fn open_location(&mut self, location: &Location) -> Result<(), crate::IdeError> {
        self.leave_place();
        let index = self.open_file(&location.path)?;

        if let Some((document, view)) = self.editors.pair_mut(index) {
            let position = crate::commands::Position { line: location.line, column: location.column };
            view.selections = SelectionSet::single(Selection::cursor(position.to_offset(document.rope())));
            view.center_cursor(document.rope());
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    const METADATA: &str =
        r#"{"packages":[{"name":"app","targets":[{"kind":["bin"],"name":"app","src_path":"/w/src/main.rs"}]}],"target_directory":"/w/target"}"#;

    fn ide(host: MockProcessHost) -> Ide {
        let fs = MemoryFs::new().with_file("/w/Cargo.toml", "").with_file("/w/src/main.rs", "fn main() {}\n").with_file("/x/solo.c", "int main() {}\n");
        let mut ide = Ide::new(test_services_with(fs, host.on("cargo metadata", MockRun::ok(METADATA))));
        ide.open_folder("/w").unwrap();
        ide.tick();
        ide
    }

    fn run_to_end(ide: &mut Ide) {
        for _ in 0..2000 {
            ide.tick();

            if ide.run.running.is_none() {
                return;
            }

            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        panic!("the run did not finish");
    }

    #[test]
    fn discovers_configurations_when_a_folder_opens() {
        let ide = ide(MockProcessHost::new());
        assert_eq!(ide.run.current().map(|config| config.name.as_str()), Some("app"));
        assert_eq!(ide.run.first(Action::Test).map(|config| config.name.as_str()), Some("cargo test"));
    }

    #[test]
    fn collects_output_problems_and_exit_status() {
        let failing =
            MockRun { stdout: String::new(), stderr: "error[E0425]: cannot find value `x`\n --> src/main.rs:1:13\n".into(), status: 101, lasts: false };
        let mut ide = ide(MockProcessHost::new().on("cargo build", failing));
        let config = ide.run.current().cloned().unwrap();
        ide.start_config(config);
        run_to_end(&mut ide);
        assert_eq!(ide.run.last_exit, Some(ExitInfo { code: Some(101), stopped: false }));
        assert_eq!(ide.run.problems.len(), 1);
        assert_eq!(ide.run.problems[0].path, "/w/src/main.rs");
        let link = ide.run.output.iter().find_map(|line| line.location.clone()).unwrap();
        assert_eq!(link, Location { path: "/w/src/main.rs".into(), line: 1, column: 13 });
        assert!(ide.dock.is_visible("run"));
        ide.open_location(&link).unwrap();
        assert_eq!(ide.editors.active_view().unwrap().selections.primary().head, 12);
    }

    #[test]
    fn maps_gutter_entries_to_configurations() {
        let ide = ide(MockProcessHost::new());
        let main = EntryPoint { kind: EntryKind::Main, name: "main".into(), line: 0 };
        let test = EntryPoint { kind: EntryKind::Test, name: "adds".into(), line: 3 };
        assert_eq!(ide.config_for_entry("/w/src/main.rs", &main).unwrap().name, "app");
        assert_eq!(ide.config_for_entry("/w/src/main.rs", &test).unwrap().steps[0].display(), "cargo test adds -- --nocapture");
        assert_eq!(ide.config_for_entry("/x/solo.c", &main).unwrap().toolchain, Toolchain::File);
        assert!(ide.config_for_entry("/x/solo.c", &test).is_none());
    }

    #[test]
    fn failed_tests_run_again_alone() {
        let all = MockRun { stdout: "test a ... ok\ntest m::b ... FAILED\ntest m::c ... FAILED\n".into(), stderr: String::new(), status: 101, lasts: false };
        let some = MockRun { stdout: "test m::b ... ok\ntest m::c ... FAILED\n".into(), stderr: String::new(), status: 101, lasts: false };
        let host = MockProcessHost::new()
            .on("cargo test -- --exact m::b m::c", some)
            .on("cargo test -- --exact m::c", MockRun::ok("test m::c ... ok\n"))
            .on("cargo test", all);
        let mut ide = ide(host);
        assert!(ide.failed_tests_config().is_err());

        for (command, failed) in [("run.test", 2), ("run.failed_tests", 1), ("run.failed_tests", 0)] {
            ide.run_command(command, serde_json::Value::Null).unwrap();
            run_to_end(&mut ide);
            assert_eq!(ide.run.failed_tests(), failed);
        }

        assert!(ide.run_command("run.failed_tests", serde_json::Value::Null).is_err(), "nothing failed any more");
    }

    #[test]
    fn resolves_tool_paths() {
        assert_eq!(resolve_tool_path("/w", "src\\main.rs"), "/w/src/main.rs");
        assert_eq!(resolve_tool_path("/w", "./a.go"), "/w/a.go");
        assert_eq!(resolve_tool_path("/w", "C:\\x\\a.c"), "C:/x/a.c");
    }

    #[test]
    fn a_single_c_file_builds_with_the_compiler_that_is_installed() {
        let host = MockProcessHost::new().installed("gcc").on("gcc", MockRun::ok("")).on("/solo/.aide/bin/app", MockRun::ok("hi"));
        let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/solo/app.c", "int main() { return 0; }\n"), host));
        ide.open_folder("/solo").unwrap();
        ide.open_file("/solo/app.c").unwrap();
        ide.run_command("run.run", serde_json::Value::Null).unwrap();
        run_to_end(&mut ide);
        assert!(ide.run.output[0].text.starts_with("> gcc -g -O0 -Wall app.c"), "{:?}", ide.run.output);
    }
}
