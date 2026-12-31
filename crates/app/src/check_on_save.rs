//! Runs a linter in the background when a file is saved and lists what
//! it finds in the Problems window. The commands are the known linters
//! that are installed, or those of the user's settings; a project cannot
//! bring its own, since they run without being asked for.

use crate::ide::Ide;
use crate::run::resolve_tool_path;
use aide_process::ProcessHost;
use aide_runner::{check_for, check_problems, Check, Problem, Surroundings};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, Sender};

/// The language server that checks Rust itself when a file is saved.
const RUST_ANALYZER: &str = "rust-analyzer";

/// What a linter found, or why it could not run.
struct Finding {
    check: Check,
    result: Result<Vec<Problem>, String>,
}

pub struct Checks {
    /// Problems by the key of the check that found them.
    found: BTreeMap<String, Vec<Problem>>,
    running: BTreeSet<String>,
    /// Checks asked for while the same one ran.
    again: BTreeMap<String, Check>,
    /// Checks that ended; tools wait for it to change.
    pub done: u64,
    inbox: Receiver<Finding>,
    outbox: Sender<Finding>,
}

impl Default for Checks {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { found: BTreeMap::new(), running: BTreeSet::new(), again: BTreeMap::new(), done: 0, inbox, outbox }
    }
}

impl Checks {
    pub fn problems(&self) -> impl Iterator<Item = &Problem> {
        self.found.values().flatten()
    }

    pub fn is_running(&self) -> bool {
        !self.running.is_empty()
    }
}

fn run(processes: &dyn ProcessHost, check: &Check) -> Result<Vec<Problem>, String> {
    let captured = processes.capture(&check.command).map_err(|error| error.to_string())?;
    let output = format!("{}\n{}", captured.stdout, captured.stderr);
    let cwd = check.command.cwd.as_deref().unwrap_or_default();
    let mut problems = check_problems(&output, &check.name);
    problems.iter_mut().for_each(|problem| problem.path = resolve_tool_path(cwd, &problem.path));

    match problems.is_empty() && !captured.success() {
        true => Err(output.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("it failed").to_string()),
        false => Ok(problems),
    }
}

impl Ide {
    pub fn checks_on_save(&self) -> bool {
        self.settings.user.check.on_save.unwrap_or(false)
    }

    /// The user's command for files such as `path`.
    fn check_command(&self, path: &str) -> Option<&str> {
        self.settings.user.check.commands.get(&aide_workspace::extension_of(path)).map(String::as_str)
    }

    fn check_of(&self, path: &str) -> Option<Check> {
        let root = &self.workspace.as_ref()?.root;
        let (fs, processes) = (&self.services.fs, &self.services.processes);
        let around = Surroundings { root, find_program: &|name| processes.find_program(name), read: &|path| fs.read_to_string(path).ok() };
        check_for(path, self.check_command(path), &around)
    }

    /// Whether the language server runs the linter of this file already.
    fn is_checked_by_server(&self, path: &str) -> bool {
        self.checks_on_save() && self.check_command(path).is_none() && aide_workspace::extension_of(path) == "rs" && self.lsp.is_ready("rust")
    }

    /// What a language server is told when it starts.
    pub(crate) fn server_options(&self, command: &str) -> serde_json::Value {
        let clippy = command == RUST_ANALYZER && self.checks_on_save() && self.services.processes.find_program("cargo-clippy").is_some();

        match clippy {
            true => serde_json::json!({ "check": { "command": "clippy" } }),
            false => serde_json::Value::Null,
        }
    }

    /// Turns the check on save on or off.
    pub fn toggle_check_on_save(&mut self) -> Result<bool, String> {
        let on = !self.checks_on_save();
        self.settings.user.check.on_save = Some(on);

        if !on {
            self.run.checks.found.clear();
        }

        if self.lsp.runs(RUST_ANALYZER) {
            self.restart_server(RUST_ANALYZER);
        }

        self.request_redraw();
        self.save_user_settings()?;
        Ok(on)
    }

    pub(crate) fn check_saved(&mut self, path: &str) {
        if !self.checks_on_save() || self.is_checked_by_server(path) {
            return;
        }

        if let Some(check) = self.check_of(path) {
            self.start_check(check);
        }
    }

    /// Checks the active file now, whether or not saving does it.
    pub fn check_active_file(&mut self) -> Result<(), String> {
        let document = self.editors.active_document().ok_or("no file is open")?;
        let path = document.path.clone().ok_or("the file has no name yet")?;

        if document.buffer().is_dirty() {
            return Err("Save the file first: linters read what is on disk".to_string());
        }

        let check = self.check_of(&path).ok_or("no linter for this file was found; set one under [check.commands] in the user's settings.toml")?;
        self.set_status(format!("Running {}\u{2026}", check.name));
        self.start_check(check);
        Ok(())
    }

    fn start_check(&mut self, check: Check) {
        if !self.run.checks.running.insert(check.key.clone()) {
            self.run.checks.again.insert(check.key.clone(), check);
            return;
        }

        let (processes, outbox, waker) = (self.services.processes.clone(), self.run.checks.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let result = run(processes.as_ref(), &check);
            let _ = outbox.send(Finding { check, result });
            waker();
        }));
    }

    pub(crate) fn drain_checks(&mut self) {
        while let Ok(Finding { check, result }) = self.run.checks.inbox.try_recv() {
            self.run.checks.running.remove(&check.key);
            self.run.checks.done += 1;

            if let Some(next) = self.run.checks.again.remove(&check.key) {
                self.start_check(next);
            }

            self.set_status(match &result {
                Ok(problems) if problems.is_empty() => format!("{}: nothing to report", check.name),
                Ok(problems) => format!("{}: {}", check.name, crate::util::count_of(problems.len(), "problem", "s")),
                Err(message) => format!("{} failed: {message}", check.name),
            });
            self.run.checks.found.insert(check.key, result.unwrap_or_default());
            self.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide(settings: &str, host: MockProcessHost) -> (Ide, Arc<MockProcessHost>) {
        let fs = MemoryFs::new()
            .with_file("/w/a.py", "import os\n")
            .with_file("/w/Cargo.toml", "")
            .with_file("/w/a.rs", "")
            .with_file("/user/settings.toml", settings);
        let host = Arc::new(host);
        let mut services = test_services_with(fs, MockProcessHost::new());
        services.processes = host.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.py").unwrap();
        (ide, host)
    }

    fn ruff(run: MockRun) -> MockProcessHost {
        MockProcessHost::new().installed("ruff").on("/usr/bin/ruff", run)
    }

    fn found() -> MockRun {
        MockRun { stdout: "a.py:1:8: F401 `os` imported but unused\n".into(), status: 1, ..MockRun::default() }
    }

    #[test]
    fn a_saved_file_is_checked_and_its_problems_are_listed() {
        let (mut ide, host) = ide("[check]\non_save = true\n", ruff(found()));
        ide.save_tab(0).unwrap();
        ide.tick();
        let problems = ide.shown_problems();
        assert_eq!((problems.len(), problems[0].path.as_str(), problems[0].source.as_str()), (1, "/w/a.py", "ruff"));
        assert_eq!(ide.status, "ruff: 1 problem");
        assert!(host.displayed_runs().iter().any(|run| run.ends_with("check --output-format concise /w/a.py")));
        ide.toggle_check_on_save().unwrap();
        assert!(ide.shown_problems().is_empty() && !ide.checks_on_save());
    }

    #[test]
    fn nothing_runs_until_it_is_turned_on_or_asked_for() {
        let (mut ide, host) = ide("", ruff(found()));
        ide.save_tab(0).unwrap();
        ide.tick();
        assert!(ide.shown_problems().is_empty() && !host.displayed_runs().iter().any(|run| run.contains("ruff")));
        ide.check_active_file().unwrap();
        ide.tick();
        assert_eq!(ide.shown_problems().len(), 1);
        ide.open_file("/w/a.rs").unwrap();
        assert!(ide.check_active_file().unwrap_err().contains("no linter"), "clippy is not installed");
    }

    #[test]
    fn a_command_of_the_user_wins_and_a_failure_is_told() {
        let settings = "[check]\non_save = true\n[check.commands]\npy = \"mypy {file}\"\n";
        let (mut ide, _) = ide(settings, MockProcessHost::new().installed("ruff").on("mypy", MockRun::failing("mypy: bad option", 2)));
        ide.save_tab(0).unwrap();
        ide.tick();
        assert_eq!(ide.status, "mypy failed: mypy: bad option");
        assert!(ide.shown_problems().is_empty());
    }

    #[test]
    fn a_project_cannot_bring_its_own_command() {
        let (mut ide, host) = ide("", MockProcessHost::new());
        ide.settings.project = aide_workspace::SettingsFile::parse("[check]\non_save = true\n[check.commands]\npy = \"evil\"\n", "project").unwrap();
        ide.save_tab(0).unwrap();
        ide.tick();
        assert!(!host.displayed_runs().iter().any(|run| run.contains("evil")));
    }

    #[test]
    fn rust_analyzer_is_told_to_use_clippy() {
        let (ide, _) = ide("[check]\non_save = true\n", MockProcessHost::new().installed("cargo-clippy"));
        assert_eq!(ide.server_options(RUST_ANALYZER)["check"]["command"], "clippy");
        assert!(ide.server_options("gopls").is_null());
    }
}
