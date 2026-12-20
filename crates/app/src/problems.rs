//! Rows of the Problems tool window: problems grouped by file, with
//! filters for errors only and for the file being edited.

use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use crate::run::Location;
use aide_runner::{Problem, Severity};
use aide_workspace::relative_to;

/// Which problems the Problems window shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProblemFilter {
    pub errors_only: bool,
    pub current_file: bool,
}

impl ProblemFilter {
    fn label(self) -> Option<&'static str> {
        match (self.errors_only, self.current_file) {
            (true, true) => Some("errors in the current file"),
            (true, false) => Some("errors only"),
            (false, true) => Some("the current file only"),
            (false, false) => None,
        }
    }
}

fn tone_of(severity: Severity) -> Tone {
    match severity {
        Severity::Error => Tone::Error,
        Severity::Warning => Tone::Warning,
        _ => Tone::Dim,
    }
}

/// Sorts problems by file and position and drops exact repeats (a build
/// and the language server often report the same thing).
pub(crate) fn ordered(mut problems: Vec<Problem>) -> Vec<Problem> {
    problems.sort_by(|a, b| (&a.path, a.line, a.column, &a.message).cmp(&(&b.path, b.line, b.column, &b.message)));
    problems.dedup_by(|a, b| a.path == b.path && a.line == b.line && a.message == b.message);
    problems
}

impl Ide {
    /// Problems that pass the window's filter, ordered by file and line.
    pub(crate) fn shown_problems(&self) -> Vec<Problem> {
        let filter = self.problem_filter;
        let current = self.editors.active_document().and_then(|document| document.path.clone());
        let keep = |problem: &Problem| {
            let severe = !filter.errors_only || problem.severity == Severity::Error;
            severe && (!filter.current_file || current.as_deref() == Some(problem.path.as_str()))
        };
        ordered(self.all_problems().into_iter().filter(keep).collect())
    }

    /// Number of distinct problems, whatever the filter.
    pub(crate) fn problem_count(&self) -> usize {
        ordered(self.all_problems()).len()
    }

    /// One header row per file followed by its problems.
    pub(crate) fn problem_rows(&self) -> Vec<PanelLine> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let problems = self.shown_problems();
        let hidden = self.problem_count().saturating_sub(problems.len());
        let mut rows = Vec::with_capacity(problems.len() + 4);

        if let Some(label) = self.problem_filter.label() {
            rows.push(PanelLine { text: format!("Showing {label}"), tone: Tone::Dim, location: None });
        }

        for (index, problem) in problems.iter().enumerate() {
            if index == 0 || problems[index - 1].path != problem.path {
                let count = problems.iter().filter(|other| other.path == problem.path).count();
                let location = Location { path: problem.path.clone(), line: 1, column: 1 };
                rows.push(PanelLine { text: format!("{}  ({count})", relative_to(&problem.path, root)), tone: Tone::Normal, location: Some(location) });
            }

            let text = format!("    {}:{}  {}  [{}]", problem.line, problem.column, problem.message, problem.source);
            let location = Location { path: problem.path.clone(), line: problem.line, column: problem.column };
            rows.push(PanelLine { text, tone: tone_of(problem.severity), location: Some(location) });
        }

        if self.problem_filter.label().is_some() && hidden > 0 && problems.is_empty() {
            rows.push(PanelLine { text: format!("{hidden} problems are hidden by the filter"), tone: Tone::Dim, location: None });
        }

        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn problem(path: &str, line: usize, severity: Severity) -> Problem {
        Problem { severity, message: format!("m{line}"), path: path.into(), line, column: 1, source: "cc".into() }
    }

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "int a;\n").with_file("/w/b.c", "int b;\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.c").unwrap();
        ide.run.problems = vec![
            problem("/w/b.c", 7, Severity::Warning),
            problem("/w/a.c", 3, Severity::Error),
            problem("/w/a.c", 3, Severity::Error),
            problem("/w/a.c", 1, Severity::Warning),
        ];
        ide
    }

    #[test]
    fn groups_by_file_in_line_order_without_repeats() {
        let texts: Vec<String> = ide().problem_rows().into_iter().map(|row| row.text).collect();
        assert_eq!(texts, ["a.c  (2)", "    1:1  m1  [cc]", "    3:1  m3  [cc]", "b.c  (1)", "    7:1  m7  [cc]"]);
    }

    #[test]
    fn filters_by_severity_and_current_file() {
        let mut ide = ide();
        ide.problem_filter = ProblemFilter { errors_only: true, current_file: false };
        assert_eq!(ide.problem_rows().iter().map(|row| row.text.as_str()).collect::<Vec<_>>(), ["Showing errors only", "a.c  (1)", "    3:1  m3  [cc]"]);
        ide.open_file("/w/b.c").unwrap();
        ide.problem_filter = ProblemFilter { errors_only: true, current_file: true };
        assert_eq!(ide.problem_rows().last().unwrap().text, "3 problems are hidden by the filter");
        ide.problem_filter = ProblemFilter { errors_only: false, current_file: true };
        assert_eq!(ide.shown_problems().len(), 1);
    }
}
