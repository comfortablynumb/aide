//! Test coverage: runs Go tests with a cover profile, or loads an lcov
//! report made by another tool, and marks covered and missed lines in the
//! editor gutter.

use crate::ide::Ide;
use aide_process::CommandSpec;
use aide_runner::{go_module_name, is_go_profile, parse_go_profile, parse_lcov, percent, Coverage, FileCoverage};
use aide_workspace::{parent_of, relative_to};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Where `coverage.run` writes the Go cover profile, inside the module.
const GO_PROFILE: &str = ".aide/coverage.out";
/// Report files looked for by "Load Coverage Report", in the open folder.
const KNOWN_REPORTS: [&str; 5] = ["lcov.info", "coverage/lcov.info", "target/lcov.info", "coverage.out", GO_PROFILE];

pub struct CoverageState {
    /// The loaded report with absolute paths.
    pub report: Option<Coverage>,
    /// Counts finished coverage runs; tools wait for it to change.
    pub runs: u64,
    /// Result of the last run: the summary line or what went wrong.
    pub last: Option<Result<String, String>>,
    inbox: Receiver<Result<String, String>>,
    outbox: Sender<Result<String, String>>,
}

impl Default for CoverageState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { report: None, runs: 0, last: None, inbox, outbox }
    }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('\\') || path.chars().nth(1) == Some(':')
}

impl Ide {
    /// The nearest folder at or above `path` that has a go.mod.
    fn go_module_dir(&self, path: &str) -> Option<String> {
        let mut folder = Some(path);

        while let Some(current) = folder {
            if self.services.fs.is_file(&format!("{current}/go.mod")) {
                return Some(current.to_string());
            }

            folder = parent_of(current);
        }

        None
    }

    /// The Go module of the active file, else the first one in the project.
    fn go_module_for_run(&self) -> Option<String> {
        let active = self.editors.active_document().and_then(|document| document.path.as_deref()).and_then(|path| self.go_module_dir(path));
        let workspace = self.workspace.as_ref()?;
        let first = || workspace.index.files().find(|file| aide_workspace::file_name_of(file) == "go.mod").and_then(parent_of).map(str::to_string);
        active.or_else(first)
    }

    /// Runs the Go tests with a cover profile in the background; the
    /// report is loaded when they finish.
    pub fn run_coverage(&mut self) -> Result<(), String> {
        let folder = self.go_module_for_run().ok_or("coverage runs are built in for Go modules only; for other languages load an lcov report")?;
        self.services.processes.find_program("go").ok_or("go is not installed")?;
        self.services.fs.create_dir_all(&format!("{folder}/.aide")).map_err(|error| error.to_string())?;
        let profile = format!("{folder}/{GO_PROFILE}");
        let spec = CommandSpec::new("go").args(["test".to_string(), format!("-coverprofile={profile}"), "./...".to_string()]).cwd(&folder);
        let (processes, outbox, waker) = (self.services.processes.clone(), self.coverage.outbox.clone(), self.waker.clone());
        self.set_status("Running tests with coverage\u{2026}");
        self.services.background.spawn(Box::new(move || {
            let result = match processes.capture(&spec) {
                Ok(_) => Ok(profile),
                Err(error) => Err(error.to_string()),
            };
            let _ = outbox.send(result);
            waker();
        }));
        Ok(())
    }

    pub(crate) fn drain_coverage(&mut self) {
        while let Ok(result) = self.coverage.inbox.try_recv() {
            let loaded = result.and_then(|profile| self.load_coverage(&profile));
            self.coverage.runs += 1;
            self.set_status(loaded.clone().unwrap_or_else(|error| format!("Coverage failed: {error}")));
            self.coverage.last = Some(loaded);
            self.request_redraw();
        }
    }

    /// Loads a Go cover profile or an lcov file and shows it; returns the
    /// summary line.
    pub fn load_coverage(&mut self, path: &str) -> Result<String, String> {
        let path = self.services.fs.absolute(path);
        let text = self.services.fs.read_to_string(&path).map_err(|error| format!("no coverage report: {error}"))?;
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).unwrap_or_default();
        let (report, base) = match is_go_profile(&text) {
            true => {
                let folder = parent_of(&path).and_then(|folder| self.go_module_dir(folder)).ok_or("the cover profile is not inside a Go module")?;
                let go_mod = self.services.fs.read_to_string(&format!("{folder}/go.mod")).map_err(|error| error.to_string())?;
                (parse_go_profile(&text, go_module_name(&go_mod).unwrap_or_default()), folder)
            }
            false => (parse_lcov(&text), root),
        };
        let resolve = |file: &str| self.services.fs.absolute(&if is_absolute(file) { file.to_string() } else { format!("{base}/{file}") });
        let files: BTreeMap<String, BTreeMap<usize, u64>> = report.files.iter().map(|(file, lines)| (resolve(file), lines.clone())).collect();

        if files.is_empty() {
            return Err("the report has no line data".to_string());
        }

        let report = Coverage { files };
        let (covered, lines) = report.totals();
        self.coverage.report = Some(report);
        Ok(format!("Coverage {}% ({covered} of {lines} lines)", percent(covered, lines)))
    }

    /// Loads the first conventional report file found in the open folder.
    pub fn load_known_coverage(&mut self) -> Result<String, String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;
        let found = KNOWN_REPORTS.iter().map(|name| format!("{root}/{name}")).find(|path| self.services.fs.is_file(path));
        let path = found.ok_or_else(|| format!("no report found; looked for {} in the project folder", KNOWN_REPORTS.join(", ")))?;
        self.load_coverage(&path)
    }

    /// Per-file coverage with paths relative to the open folder.
    pub fn coverage_summary(&self) -> Vec<FileCoverage> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let relative = |file: FileCoverage| FileCoverage { path: relative_to(&file.path, root).to_string(), ..file };
        self.coverage.report.as_ref().map(|report| report.summary().into_iter().map(relative).collect()).unwrap_or_default()
    }

    /// Hit counts of the lines of `path`, if a report covers it.
    pub(crate) fn line_coverage(&self, path: Option<&String>) -> Option<&BTreeMap<usize, u64>> {
        self.coverage.report.as_ref()?.files.get(path?)
    }

    /// An edited file no longer matches the report, so its marks go.
    pub(crate) fn coverage_forget(&mut self, path: &str) {
        if let Some(report) = &mut self.coverage.report {
            report.files.remove(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, test_services_with};
    use aide_editor::EditorAction;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    const PROFILE: &str = "mode: set\nexample.com/demo/main.go:3.13,5.2 1 1\nexample.com/demo/main.go:7.12,9.2 1 0\n";

    fn go_project() -> MemoryFs {
        MemoryFs::new()
            .with_file("/w/demo/go.mod", "module example.com/demo\n")
            .with_file("/w/demo/main.go", "package main\n\nfunc a() {\n}\n")
            .with_file("/w/demo/.aide/coverage.out", PROFILE)
    }

    #[test]
    fn a_go_coverage_run_marks_lines_and_reports_the_share() {
        let processes = MockProcessHost::default().installed("go").on("go test", MockRun::ok("ok"));
        let mut ide = Ide::new(test_services_with(go_project(), processes));
        ide.open_folder("/w").unwrap();
        ide.run_coverage().unwrap();
        ide.drain_coverage();
        assert_eq!(ide.coverage.last, Some(Ok("Coverage 50% (3 of 6 lines)".to_string())));
        assert_eq!(ide.coverage_summary(), [FileCoverage { path: "demo/main.go".into(), covered: 3, lines: 6 }]);
        let path = "/w/demo/main.go".to_string();
        assert_eq!(ide.line_coverage(Some(&path)).unwrap()[&8], 0);
        ide.open_file(&path).unwrap();
        ide.edit(EditorAction::Insert("x".into()));
        ide.lsp_sync();
        assert!(ide.line_coverage(Some(&path)).is_none(), "an edited file loses its marks");
    }

    #[test]
    fn lcov_reports_resolve_against_the_open_folder() {
        let fs = MemoryFs::new()
            .with_file("/w/src/a.c", "int a;\n")
            .with_file("/w/lcov.info", "SF:src/a.c\nDA:1,3\nend_of_record\nSF:/w/b.c\nDA:2,0\nend_of_record\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        assert_eq!(ide.load_known_coverage().unwrap(), "Coverage 50% (1 of 2 lines)");
        assert_eq!(ide.coverage_summary().iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["b.c", "src/a.c"]);
        assert!(ide.run_coverage().unwrap_err().contains("Go modules only"));
        assert!(ide.load_coverage("/w/missing.info").is_err());
    }
}
