//! Questions about a check that failed on GitHub: what it was, the part
//! of its log that tells why, and the code that names.

use super::text::{fenced, paragraphs, LINE_CHARS};
use crate::ide::Ide;
use crate::panels::PanelLine;
use crate::util::{count_of, truncate};
use aide_vcs::{CiCheck, CiState};
use std::ops::Range;

const FAILED: &str = "Find out why this check failed and fix it.";
/// Lines of the log that go along: around the first error, and at the end.
const BEFORE_ERROR: usize = 5;
const AFTER_ERROR: usize = 45;
const AT_THE_END: usize = 100;

/// The lines of a log that tell most about why it failed.
fn telling(count: usize, error: Option<usize>) -> Vec<Range<usize>> {
    let end = count.saturating_sub(AT_THE_END)..count;
    let first = error.map(|error| error.saturating_sub(BEFORE_ERROR)..(error + AFTER_ERROR).min(count));

    match first {
        Some(first) if first.end + BEFORE_ERROR < end.start => vec![first, end],
        // The two meet: a gap of a few lines is not worth a note.
        first => std::iter::once(first.map_or(end.start, |first| first.start.min(end.start))..count).collect(),
    }
}

/// Those lines, with a note about what is left out between them.
fn excerpt(lines: &[PanelLine], ranges: &[Range<usize>]) -> String {
    let (mut text, mut next) = (Vec::new(), 0);

    for range in ranges {
        if range.start > next {
            text.push(format!("... ({} left out)", count_of(range.start - next, "line", "s")));
        }

        text.extend(lines[range.clone()].iter().map(|line| truncate(&line.text, LINE_CHARS)));
        next = range.end;
    }

    text.join("\n")
}

fn ended(check: &CiCheck) -> &'static str {
    match check.state {
        CiState::Failed => "failed",
        CiState::Running => "is still running",
        CiState::Passed => "passed",
        CiState::Skipped => "was skipped",
    }
}

impl Ide {
    /// Asks why the selected check of the GitHub tab failed, or leaves
    /// the question to be typed when it did not. A log that is not there
    /// yet is waited for.
    pub fn ask_about_check(&mut self) -> Result<(), String> {
        let (branch, commit) = match self.github_here() {
            Some(entry) => (entry.branch.clone(), entry.question.as_ref().map(|question| question.commit.chars().take(10).collect::<String>())),
            None => return Err("GitHub was not asked about this branch yet: open the GitHub tab of the Git window".to_string()),
        };
        let check = self.selected_check().cloned().ok_or("there is no check to ask about")?;

        if self.log_is_awaited(&check) {
            self.show_github();
            self.sync_job_log();
            self.vcs.ui.github.asks = true;
            self.set_status("The question is written once the log is read\u{2026}");
            return Ok(());
        }

        let of = commit.map(|commit| format!(" for the commit `{commit}`")).unwrap_or_default();
        let on = if branch.is_empty() { String::new() } else { format!(" of the branch `{branch}`") };
        let title = format!("The check `{}` of `{}` {} on GitHub{of}{on}.", check.name, check.group, ended(&check));
        let question = if check.state == CiState::Failed { FAILED } else { "" };
        let log = self.log_text(&check);
        self.hand_to_agent(&format!("{}\n\n{question}", paragraphs([title, log])))
    }

    /// Whether the log of the check is still being read, or was not yet.
    fn log_is_awaited(&self, check: &CiCheck) -> bool {
        let log = &self.vcs.ui.github.log;
        check.has_log() && (!log.is_of(check) || log.is_awaited())
    }

    /// What the log says, and how the agent reads all of it.
    fn log_text(&self, check: &CiCheck) -> String {
        let log = &self.vcs.ui.github.log;
        let page = format!("Its page is {}.", check.url);

        if !check.has_log() || log.lines.is_empty() {
            return paragraphs([check.note.clone(), page]);
        }

        let ranges = telling(log.lines.len(), log.error);
        let places = ranges.iter().flat_map(|range| &log.lines[range.clone()]).filter_map(|line| line.location.clone());
        let form = if check.state == CiState::Failed { "--log-failed" } else { "--log" };
        let whole =
            check.repository().zip(check.job).map(|(repository, job)| format!("`gh run view --repo {repository} --job {job} {form}` prints all of it."));
        let title = format!("Its log, {}:", count_of(log.lines.len(), "line", "s"));
        paragraphs([title, fenced("", &excerpt(&log.lines, &ranges)), whole.unwrap_or(page), self.code_at(places.collect())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Tone;

    #[test]
    fn the_first_error_and_the_end_of_a_log_go_along() {
        let telling = |count, error| telling(count, error).into_iter().map(|range| (range.start, range.end)).collect::<Vec<_>>();
        assert_eq!(telling(80, Some(3)), [(0, 80)]);
        assert_eq!(telling(300, None), [(200, 300)]);
        assert_eq!(telling(300, Some(290)), [(200, 300)], "the error is at the end");
        assert_eq!(telling(300, Some(160)), [(155, 300)], "the two meet");
        assert_eq!(telling(1000, Some(200)), [(195, 245), (900, 1000)]);
    }

    #[test]
    fn what_is_left_out_is_counted() {
        let lines: Vec<PanelLine> = (1..=6).map(|line| PanelLine { text: line.to_string(), tone: Tone::Normal, location: None }).collect();
        assert_eq!(excerpt(&lines, &[1..2, 4..6]), "... (1 line left out)\n2\n... (2 lines left out)\n5\n6");
        assert_eq!(excerpt(&lines, std::slice::from_ref(&(0..6))), "1\n2\n3\n4\n5\n6");
    }
}
