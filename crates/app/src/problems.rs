//! Rows of the Problems tool window: problems grouped by file, with
//! filters for errors only and for the file being edited.

use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use crate::run::Location;
use aide_runner::{Problem, Severity};
use aide_text::RopeExt;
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

    /// Goes to the problem after or before the caret, through all files;
    /// the filter of the Problems window counts here, too.
    pub fn go_to_problem(&mut self, forward: bool) -> Result<Problem, String> {
        let problems: Vec<Problem> = self.shown_problems().into_iter().filter(|problem| problem.severity != Severity::Hint).collect();
        let (path, line, column) = self.caret_position().unwrap_or_default();
        let here = (path.as_str(), line, column);
        let place = |problem: &Problem| (problem.path.clone(), problem.line, problem.column);
        let after = |problem: &Problem| (problem.path.as_str(), problem.line, problem.column) > here;
        let before = |problem: &Problem| (problem.path.as_str(), problem.line, problem.column) < here;
        let index = match forward {
            true => problems.iter().position(after).or(Some(0)),
            false => problems.iter().rposition(before).or(problems.len().checked_sub(1)),
        };
        let index = index.filter(|index| *index < problems.len()).ok_or("there are no problems")?;
        let problem = problems[index].clone();
        let (path, line, column) = place(&problem);
        self.open_location(&Location { path, line, column }).map_err(|error| error.to_string())?;
        self.set_status(format!("{} ({} of {})", problem.message.lines().next().unwrap_or_default(), index + 1, problems.len()));
        Ok(problem)
    }

    fn caret_position(&self) -> Option<(String, usize, usize)> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let point = document.rope().offset_to_point(view.selections.primary().head);
        Some((document.path.clone()?, point.line + 1, point.column + 1))
    }

    /// The problems shown in `rows` of the window; the row of a file
    /// stands for all of its problems.
    pub(crate) fn problems_in_rows(&self, rows: std::ops::RangeInclusive<usize>) -> Vec<Problem> {
        let mut row = usize::from(self.problem_filter.label().is_some());
        let mut file = None;
        let mut whole_file = false;
        let mut found = Vec::new();

        for problem in self.shown_problems() {
            if file.as_ref() != Some(&problem.path) {
                file = Some(problem.path.clone());
                whole_file = rows.contains(&row);
                row += 1;
            }

            if whole_file || rows.contains(&row) {
                found.push(problem);
            }

            row += 1;
        }

        found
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
    fn goes_through_the_problems_of_all_files() {
        let mut ide = ide();
        ide.services.fs.write("/w/a.c", b"int a;\nint b;\nint c;\n").unwrap();
        ide.services.fs.write("/w/b.c", "\n".repeat(9).as_bytes()).unwrap();
        ide.close_tab(0);
        ide.open_file("/w/a.c").unwrap();
        let mut step = |forward: bool| ide.go_to_problem(forward).map(|problem| (problem.path, problem.line)).unwrap();
        assert_eq!(step(true), ("/w/a.c".to_string(), 3), "the caret is on the first one");
        assert_eq!(step(true), ("/w/b.c".to_string(), 7));
        assert_eq!(step(true), ("/w/a.c".to_string(), 1), "and from the last to the first");
        assert_eq!(step(false), ("/w/b.c".to_string(), 7));
        assert_eq!(ide.status, "m7 (3 of 3)");
        ide.run.problems.clear();
        assert!(ide.go_to_problem(true).is_err());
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
