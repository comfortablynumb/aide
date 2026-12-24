//! Rewriting the latest commits of a branch: the plan, and the command
//! line that makes `git rebase --interactive` follow it without asking.

use crate::log::Commit;
use serde::{Deserialize, Serialize};

/// What happens to a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// It stays as it is.
    #[default]
    Pick,
    /// It stays with another message.
    Reword,
    /// It becomes a part of the one before; both messages are kept.
    Squash,
    /// The same, without its message.
    Fixup,
    /// It is left out.
    Drop,
}

impl Step {
    pub fn title(self) -> &'static str {
        match self {
            Step::Pick => "Pick",
            Step::Reword => "Reword",
            Step::Squash => "Squash",
            Step::Fixup => "Fixup",
            Step::Drop => "Drop",
        }
    }

    fn joins(self) -> bool {
        matches!(self, Step::Squash | Step::Fixup)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedCommit {
    pub commit: Commit,
    pub step: Step,
    /// The new message of a commit that is reworded.
    pub message: Option<String>,
}

/// The commits to go over, the oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RebasePlan {
    /// The commit they go on top of; `None` when the first of them is the
    /// first of the repository.
    pub base: Option<String>,
    pub commits: Vec<PlannedCommit>,
}

/// Puts text between quotes for the shell that git runs.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

impl RebasePlan {
    pub fn new(base: Option<String>, commits: Vec<Commit>) -> Self {
        Self { base, commits: commits.into_iter().map(|commit| PlannedCommit { commit, step: Step::Pick, message: None }).collect() }
    }

    /// Moves the commit `index` by `delta` places; returns its new place.
    pub fn shift(&mut self, index: usize, delta: isize) -> usize {
        let to = index.saturating_add_signed(delta).min(self.commits.len().saturating_sub(1));

        if index < self.commits.len() {
            let commit = self.commits.remove(index);
            self.commits.insert(to, commit);
        }

        to
    }

    /// Why the plan cannot be carried out.
    pub fn check(&self) -> Result<(), String> {
        let mut kept = self.commits.iter().filter(|planned| planned.step != Step::Drop);

        match kept.next() {
            None if self.base.is_none() => Err("at least one commit has to stay".to_string()),
            Some(first) if first.step.joins() => {
                Err(format!("{} \u{201C}{}\u{201D} has no commit before it to go into", first.step.title(), first.commit.subject))
            }
            _ => Ok(()),
        }
    }

    /// The new messages and the names of the files in `folder` they go to.
    pub fn messages(&self, folder: &str) -> Vec<(String, &str)> {
        let reworded = self.commits.iter().enumerate().filter(|(_, planned)| planned.step == Step::Reword);
        reworded.filter_map(|(index, planned)| Some((format!("{folder}/message-{index}"), planned.message.as_deref()?))).collect()
    }

    /// The instructions for git. A new message is set by a command of its
    /// own, so that no editor has to open.
    pub fn todo(&self, folder: &str) -> String {
        let mut todo = String::new();
        let mut messages = self.messages(folder).into_iter().peekable();

        for (index, planned) in self.commits.iter().enumerate() {
            let verb = match planned.step {
                Step::Pick | Step::Reword => "pick",
                Step::Squash => "squash",
                Step::Fixup => "fixup",
                Step::Drop => "drop",
            };
            todo.push_str(&format!("{verb} {} {}\n", planned.commit.hash, planned.commit.subject));

            if let Some((file, _)) = messages.next_if(|(file, _)| *file == format!("{folder}/message-{index}")) {
                todo.push_str(&format!("exec git commit --amend --quiet --file={}\n", quoted(&file)));
            }
        }

        todo
    }

    /// The command that follows the instructions in the file `todo`:
    /// what git takes for an editor copies them over its own.
    pub fn args(&self, todo: &str) -> Vec<String> {
        let editor = format!("sequence.editor=cp {}", quoted(todo));
        let onto = self.base.clone().unwrap_or_else(|| "--root".to_string());
        ["-c", &editor, "-c", "core.editor=true", "rebase", "--interactive", "--no-autosquash", "--autostash", &onto].map(str::to_string).to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(steps: &[(&str, Step)]) -> RebasePlan {
        let commit =
            |hash: &str| Commit { hash: hash.into(), author: "Ana".into(), date: "2026-01-02".into(), subject: format!("Do {hash}"), tags: Vec::new() };
        let mut plan = RebasePlan::new(Some("base".into()), steps.iter().map(|(hash, _)| commit(hash)).collect());
        plan.commits.iter_mut().zip(steps).for_each(|(planned, (_, step))| planned.step = *step);
        plan
    }

    #[test]
    fn the_plan_becomes_instructions_for_git() {
        let mut plan = plan(&[("a1", Step::Reword), ("b2", Step::Squash), ("c3", Step::Drop), ("d4", Step::Reword)]);
        plan.commits[0].message = Some("Better\n\nWhy.".into());
        assert_eq!(plan.messages("/it's"), [("/it's/message-0".to_string(), "Better\n\nWhy.")], "without a new message the old one stays");
        let expected = "pick a1 Do a1\nexec git commit --amend --quiet --file='/it'\\''s/message-0'\nsquash b2 Do b2\ndrop c3 Do c3\npick d4 Do d4\n";
        assert_eq!(plan.todo("/it's"), expected);
        assert_eq!(plan.args("/g/todo")[1], "sequence.editor=cp '/g/todo'");
        assert_eq!(plan.args("/g/todo").last().unwrap(), "base");
    }

    #[test]
    fn a_plan_that_cannot_work_is_refused() {
        assert!(plan(&[("a", Step::Drop), ("b", Step::Fixup)]).check().unwrap_err().starts_with("Fixup \u{201C}Do b\u{201D} has no commit"));
        let mut nothing = plan(&[("a", Step::Drop)]);
        assert!(nothing.check().is_ok());
        nothing.base = None;
        assert!(nothing.check().is_err());
        assert_eq!(nothing.args("t").last().unwrap(), "--root");
    }

    #[test]
    fn commits_change_places() {
        let mut plan = plan(&[("a", Step::Pick), ("b", Step::Pick), ("c", Step::Pick)]);
        assert_eq!((plan.shift(0, 1), plan.shift(2, 5), plan.shift(1, -9)), (1, 2, 0));
        let order: Vec<&str> = plan.commits.iter().map(|planned| planned.commit.hash.as_str()).collect();
        assert_eq!(order, ["a", "b", "c"]);
    }
}
