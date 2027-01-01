//! Review of the agent's file changes: a write is shown as a diff in the
//! Agent tool window and happens only once it is accepted.

use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use crate::run::Location;
use aide_vcs::{count_changes, diff_lines, hunks, DiffLine, LineKind};
use serde_json::Value;

const CONTEXT_LINES: usize = 3;
const MAX_DIFF_ROWS: usize = 400;

/// A write the agent asked for that waits for a decision.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingWrite {
    pub(crate) request: Value,
    pub path: String,
    pub(crate) content: String,
    pub diff: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
}

fn diff_row(path: &str, line: &DiffLine) -> PanelLine {
    let (mark, tone) = match line.kind {
        LineKind::Same => (' ', Tone::Dim),
        LineKind::Added => ('+', Tone::Good),
        LineKind::Removed => ('-', Tone::Error),
        LineKind::Hunk => ('@', Tone::Link),
    };
    let text = if line.kind == LineKind::Hunk { format!("  {}", line.text) } else { format!("  {mark} {}", line.text) };
    PanelLine { text, tone, location: Some(Location { path: path.to_string(), line: line.new_line, column: 1 }) }
}

impl Ide {
    fn review_enabled(&self) -> bool {
        let settings = &self.settings;
        settings.project.agent.review_edits.or(settings.user.agent.review_edits).unwrap_or(true)
    }

    /// Text the agent's write would replace: the buffer if the file is
    /// open, else the file, else nothing (a new file).
    fn text_before_write(&self, path: &str) -> String {
        let open = self.editors.find_path(path).and_then(|index| self.editors.document(index)).map(|document| document.buffer().text());
        open.or_else(|| self.services.fs.read_to_string(path).ok()).unwrap_or_default()
    }

    /// Handles a write request: queued for review, or done at once when
    /// review is off.
    pub(crate) fn agent_write_requested(&mut self, request: Value, path: &str, content: String) {
        let path = match self.agent_path(path) {
            Ok(path) if self.review_enabled() => path,
            _ => {
                let answer = self.agent_write(path, &content).map(|()| Value::Null);
                return self.agent_reply(&request, answer);
            }
        };
        let lines = diff_lines(&self.text_before_write(&path), &content);
        let (added, removed) = count_changes(&lines);
        let question = format!("accept or reject the change to {}", self.relative_path(&path));
        self.agent.reviews.push_back(PendingWrite { request, path, content, diff: hunks(&lines, CONTEXT_LINES), added, removed });
        self.agent_news(crate::news::AgentNews::Asks(question));
    }

    /// Accepts or rejects the oldest write under review.
    pub fn agent_review(&mut self, accept: bool) -> Result<String, String> {
        let review = self.agent.reviews.pop_front().ok_or("the agent has no change waiting for review")?;
        let answer = match accept {
            true => self.agent_write(&review.path, &review.content).map(|()| Value::Null),
            false => Err("the user rejected this change".to_string()),
        };
        let verdict = if accept { "Accepted" } else { "Rejected" };
        let summary = format!("{verdict} the change to {} (+{} \u{2212}{})", self.relative_path(&review.path), review.added, review.removed);
        let failure = answer.as_ref().err().filter(|_| accept).cloned();
        self.agent_reply(&review.request, answer);
        self.agent.say(crate::agent::Speaker::Info, summary.clone());
        failure.map_or(Ok(summary), Err)
    }

    fn relative_path(&self, path: &str) -> String {
        aide_workspace::relative_to(path, &self.agent_home().unwrap_or_default()).to_string()
    }

    /// Rows of the write under review; the second value is the option a
    /// row selects (0 accepts, 1 rejects).
    pub(crate) fn review_rows(&self) -> Vec<(PanelLine, Option<usize>)> {
        let Some(review) = self.agent.reviews.front() else {
            return Vec::new();
        };
        let plain = |text: String, tone: Tone| PanelLine { text, tone, location: None };
        let waiting = match self.agent.reviews.len() {
            1 => String::new(),
            count => format!("  ({} more waiting)", count - 1),
        };
        let title = format!("Review change to {} (+{} \u{2212}{}){waiting}", self.relative_path(&review.path), review.added, review.removed);
        let mut rows = vec![(plain(title, Tone::Warning), None)];
        rows.extend(review.diff.iter().take(MAX_DIFF_ROWS).map(|line| (diff_row(&review.path, line), None)));

        if review.diff.len() > MAX_DIFF_ROWS {
            rows.push((plain(format!("  \u{2026} {} more lines", review.diff.len() - MAX_DIFF_ROWS), Tone::Dim), None));
        }

        rows.push((plain("  [1] Accept".into(), Tone::Link), Some(0)));
        rows.push((plain("  [2] Reject".into(), Tone::Link), Some(1)));
        rows
    }
}
