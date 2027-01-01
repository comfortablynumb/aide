//! The log of a job of GitHub Actions, with the places it names in files
//! of the project as links.

use super::ask::run_gh;
use super::Trouble;
use crate::panels::{PanelLine, Tone};
use crate::run::{named_place, resolve_tool_path, Location};
use crate::terminal::strip_ansi;
use crate::util::{count_of, truncate};
use aide_process::ProcessHost;
use aide_runner::ProblemParser;
use aide_vcs::{job_log_args, parse_job_log, CiCheck, CiState, LogKind, LogLine};
use aide_workspace::{file_name_of, Paths};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Lines that are kept, the last ones, and characters of each.
const MOST_LINES: usize = 20_000;
const LONGEST: usize = 2_000;
const NO_LOG: &str = "GitHub has no log of this job";
/// Said until the log is there.
pub(super) const READING: &str = "Reading the log\u{2026}";

/// The log of the check that is selected.
#[derive(Debug, Default)]
pub struct JobLog {
    /// The job it is of, and how that stood then.
    pub(super) of: Option<(u64, CiState)>,
    pub lines: Vec<PanelLine>,
    /// Said in place of lines.
    pub note: String,
    /// The first line that tells of an error.
    pub error: Option<usize>,
}

impl JobLog {
    /// It is the log of this check as it stands now.
    pub(crate) fn is_of(&self, check: &CiCheck) -> bool {
        self.of.is_some() && self.of == check.job.map(|job| (job, check.state))
    }

    /// It is being read.
    pub(crate) fn is_awaited(&self) -> bool {
        self.note == READING
    }
}

/// Which log is read, and the project it is about.
pub(super) struct LogRequest {
    pub root: String,
    pub files: Arc<Paths>,
    /// The repository that the job ran in, as `gh` wants it named.
    pub repository: String,
    pub job: u64,
    pub state: CiState,
}

/// A place as the log has it.
type Named = (String, usize, usize);

/// Lines of tests that failed, in the words of many programs.
fn tells_of_failure(text: &str) -> bool {
    let start = text.trim_start();
    let starts = ["error", "Error", "FAIL", "--- FAIL", "not ok", "\u{2715}", "\u{2717}", "\u{2716}", "panic:"];
    starts.iter().any(|word| start.starts_with(word)) || text.ends_with("... FAILED")
}

fn tone_of(line: &LogLine, has_place: bool) -> Tone {
    match line.kind {
        LogKind::Error => Tone::Error,
        LogKind::Warning => Tone::Warning,
        LogKind::Title => Tone::Dim,
        LogKind::Plain if tells_of_failure(&line.text) => Tone::Error,
        LogKind::Plain if line.text.trim_start().starts_with("warning") => Tone::Warning,
        LogKind::Plain if has_place => Tone::Link,
        LogKind::Plain => Tone::Normal,
    }
}

/// The place a line names, relative to the folder of the job. What is
/// elsewhere on the machine that ran it is not here.
fn place_in(parser: &mut ProblemParser, text: &str) -> Option<Named> {
    let problem = parser.feed(text).map(|problem| (problem.path, problem.line, problem.column));
    let (path, line, column) = problem.or_else(|| named_place(text))?;
    let path = resolve_tool_path("", &path);
    let is_elsewhere = path.starts_with(['/', '~']) || path.get(1..2) == Some(":");
    (!is_elsewhere).then_some((path, line, column))
}

/// The files of the project that the log names. A job can have run in a
/// folder below the top one: then the end of the path has to fit exactly
/// one file.
fn files_named<'a>(named: &[Option<Named>], files: &'a Paths) -> HashMap<String, Vec<&'a str>> {
    let names: HashSet<&str> = named.iter().flatten().map(|(path, ..)| file_name_of(path)).collect();
    let mut found: HashMap<String, Vec<&str>> = HashMap::new();

    for file in files.files().filter(|file| names.contains(file_name_of(file))) {
        found.entry(file_name_of(file).to_string()).or_default().push(file);
    }

    found
}

fn find_file(root: &str, found: &HashMap<String, Vec<&str>>, path: &str) -> Option<String> {
    let (direct, ending) = (format!("{root}/{path}"), format!("/{path}"));
    let files = found.get(file_name_of(path))?;
    let mut fits = files.iter().filter(|file| file.ends_with(&ending));

    match (files.contains(&direct.as_str()), fits.next(), fits.next()) {
        (true, ..) => Some(direct),
        (false, Some(only), None) => Some(only.to_string()),
        _ => None,
    }
}

/// The lines of a log as they are shown.
pub(super) fn shown_lines(log: Vec<LogLine>, root: &str, files: &Paths) -> Vec<PanelLine> {
    let mut parser = ProblemParser::default();
    let clean = |line: LogLine| LogLine { text: truncate(&strip_ansi(&line.text), LONGEST), ..line };
    let lines: Vec<LogLine> = log.into_iter().map(clean).collect();
    let named: Vec<Option<Named>> = lines.iter().map(|line| place_in(&mut parser, &line.text)).collect();
    let found = files_named(&named, files);
    let shown = |(line, named): (LogLine, Option<Named>)| {
        let place = named.and_then(|(path, at, column)| Some(Location { path: find_file(root, &found, &path)?, line: at, column }));
        PanelLine { tone: tone_of(&line, place.is_some()), text: line.text, location: place }
    };
    lines.into_iter().zip(named).map(shown).collect()
}

/// Reads the log of a job: of the steps that failed, and all of it when
/// none did.
pub(super) fn read_log(processes: &dyn ProcessHost, request: &LogRequest) -> JobLog {
    let asked = |failed| run_gh(processes, &request.root, job_log_args(&request.repository, request.job, failed), None);
    let of = Some((request.job, request.state));
    let note = |note: String| JobLog { of, note, ..JobLog::default() };
    let log = match asked(request.state == CiState::Failed) {
        // No step of a job fails that is cancelled before it starts.
        Ok(log) if log.trim().is_empty() => asked(false),
        log => log,
    };

    match log {
        Ok(log) if log.trim().is_empty() => note(NO_LOG.to_string()),
        Err(Trouble::Said(why)) if why.starts_with("log not found") => note(NO_LOG.to_string()),
        Err(trouble) => note(trouble.text()),
        Ok(log) => {
            let mut lines = parse_job_log(&log, file_name_of(&request.repository));
            let left_out = lines.len().saturating_sub(MOST_LINES);
            lines.drain(..left_out);
            let mut lines = shown_lines(lines, &request.root, &request.files);

            if left_out > 0 {
                let text = format!("{} before this are left out: the page on GitHub has all of them", count_of(left_out, "line", "s"));
                lines.insert(0, PanelLine { text, tone: Tone::Dim, location: None });
            }

            let error = lines.iter().position(|line| line.tone == Tone::Error);
            JobLog { of, lines, note: String::new(), error }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_workspace::{FileIndex, ScanEntry};

    fn paths(files: &[&str]) -> Arc<Paths> {
        let entries: Vec<ScanEntry> = files.iter().map(|path| ScanEntry { path: path.to_string(), is_dir: false }).collect();
        FileIndex::new("/w", &entries).snapshot()
    }

    fn shown(lines: &[&str], files: &[&str]) -> Vec<(Tone, Option<String>)> {
        let lines = lines.iter().map(|text| LogLine { kind: LogKind::Plain, text: text.to_string() }).collect();
        let place = |place: Location| format!("{}:{}:{}", place.path, place.line, place.column);
        shown_lines(lines, "/w", &paths(files)).into_iter().map(|line| (line.tone, line.location.map(place))).collect()
    }

    #[test]
    fn places_lead_to_the_files_of_the_project() {
        let lines = ["\u{1b}[31merror[E0308]\u{1b}[0m: mismatched types", "  --> crates/app/src/menu.rs:12:5", "  --> src/one.rs:3:1", "  --> src/lib.rs:3:1"];
        let files = ["/w/crates/app/src/menu.rs", "/w/crates/app/src/one.rs", "/w/crates/a/src/lib.rs", "/w/crates/b/src/lib.rs"];
        assert_eq!(
            shown(&lines, &files),
            [
                (Tone::Error, None),
                (Tone::Link, Some("/w/crates/app/src/menu.rs:12:5".to_string())),
                // The job ran in a folder below.
                (Tone::Link, Some("/w/crates/app/src/one.rs:3:1".to_string())),
                (Tone::Normal, None),
            ],
            "the end of a path that fits two files fits none"
        );
    }

    #[test]
    fn what_is_elsewhere_on_the_machine_is_no_link() {
        let lines = ["  --> /home/runner/.cargo/registry/src/x/serde/src/lib.rs:3:1", "C:\\tools\\node\\main.js:4:1"];
        assert_eq!(shown(&lines, &["/w/src/lib.rs", "/w/main.js"]), [(Tone::Normal, None), (Tone::Normal, None)]);
    }

    #[test]
    fn failures_stand_out() {
        let tone = |text: &str, kind| tone_of(&LogLine { kind, text: text.to_string() }, false);
        assert_eq!(tone("Process completed with exit code 1.", LogKind::Error), Tone::Error);
        assert_eq!([tone("test a::b ... FAILED", LogKind::Plain), tone("--- FAIL: TestA (0.00s)", LogKind::Plain)], [Tone::Error, Tone::Error]);
        assert_eq!([tone("warning: unused", LogKind::Plain), tone("Run make", LogKind::Title)], [Tone::Warning, Tone::Dim]);
    }
}
