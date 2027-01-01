//! What changes the repository as a whole: merging, rebasing, pulling
//! and pushing, which run in the background, putting changes aside, and
//! changing the last commit.

use super::load::Loaded;
use super::{GitTab, LogOf};
use crate::ide::{Focus, Ide};
use crate::popup::{Popup, PopupAction, PopupItem, PopupMode};
use crate::vcs::run_git;
use aide_process::{CommandSpec, ProcessHost};
use aide_vcs::{parse_branches, parse_stashes, parse_tracking, stash_args, stash_use_args, tracking_args, Stash, StashUse, TagUse, STASH_LIST};

/// What the commands of a stash are called.
const STASH: &str = "Stash";

/// What is chosen from a list: a branch, or a stash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitPick {
    /// The branch to merge into the current one.
    Merge,
    /// The branch whose commits go under those of the current one.
    Rebase,
    Stash(StashUse),
    /// The branch whose commits the Log tab shows.
    Log,
    Tag(TagUse),
}

impl GitPick {
    pub fn title(self) -> &'static str {
        match self {
            GitPick::Merge => "Merge into the Current Branch",
            GitPick::Rebase => "Rebase the Current Branch onto",
            GitPick::Log => "Show the Log of",
            GitPick::Tag(TagUse::Show) => "Show the Log of Tag",
            GitPick::Tag(TagUse::Push) => "Push Tag",
            GitPick::Tag(TagUse::Delete) => "Delete Tag",
            GitPick::Tag(TagUse::DeleteRemote) => "Delete Tag on the Remote",
            GitPick::Stash(StashUse::Pop) => "Unstash: Bring Changes Back",
            GitPick::Stash(StashUse::Apply) => "Apply Stash and Keep It",
            GitPick::Stash(StashUse::Drop) => "Drop Stash for Good",
        }
    }
}

/// The git command running in the background.
#[derive(Debug, Default)]
pub struct GitJob {
    /// What it does: `Merge topic`.
    pub running: Option<String>,
    /// The repositories whose files it changes.
    pub(crate) folders: Vec<String>,
    /// Commands finished, and how the last one ended.
    pub done: u64,
    pub result: Option<Result<String, String>>,
}

/// Whether git stopped for the user to resolve something.
fn is_conflict(message: &str) -> bool {
    ["CONFLICT", "could not apply", "fix conflicts", "needs merge"].iter().any(|sign| message.contains(sign))
}

/// Why a command failed, from all it said.
fn reason(message: &str) -> &str {
    let said = |line: &&str| line.starts_with("error:") || line.starts_with("fatal:");
    message.lines().find(said).or(message.lines().next()).unwrap_or_default()
}

/// Runs git and returns what it printed; on failure on both streams,
/// since git tells of conflicts on the one and of the rest on the other.
pub(crate) fn run_job(processes: &dyn ProcessHost, cwd: &str, args: Vec<String>) -> Result<String, String> {
    let captured = processes.capture(&CommandSpec::new("git").args(args).cwd(cwd)).map_err(|error| error.to_string())?;
    let (out, err) = (captured.stdout.trim(), captured.stderr.trim());

    match captured.success() {
        true => Ok(if out.is_empty() { err } else { out }.to_string()),
        false => Err(format!("{err}\n{out}").trim().to_string()),
    }
}

/// Settings of git for what a plain push sends where, with which it does
/// not refuse a branch that follows one of another name.
const OWN_PUSH: [&str; 4] = ["upstream", "tracking", "current", "matching"];

/// Arguments of git that send the commits of `branch`, which follows
/// another one or not. Git refuses a branch that is on no remote yet, and
/// one that only follows the main branch it was made from: these are
/// created on the remote.
fn push_args(processes: &dyn ProcessHost, root: &str, (branch, follows): (&str, bool)) -> Result<Vec<String>, String> {
    let plain = vec!["push".to_string()];

    // Git itself says what is wrong when no branch is checked out.
    if branch.is_empty() {
        return Ok(plain);
    }

    let git = |args: &[String]| run_git(processes, root, args);
    let tracking = parse_tracking(&git(&tracking_args(branch))?, branch);
    let configured = || git(&["config", "push.default"].map(str::to_string)).is_ok_and(|how| OWN_PUSH.contains(&how.trim()));

    if follows && (tracking.pushed.is_some() || configured()) {
        return Ok(plain);
    }

    let remotes = git(&["remote".to_string()])?;
    let names: Vec<&str> = remotes.lines().map(str::trim).filter(|name| !name.is_empty()).collect();
    let known = tracking.pushed.map(|pushed| pushed.remote).or(tracking.push_remote).filter(|name| names.contains(&name.as_str()));
    let usual = names.iter().find(|name| **name == "origin").or(names.first()).map(|name| name.to_string());
    let remote = known.or(usual).ok_or("there is no remote to push to: add one with `git remote add origin <address>`")?;
    Ok(vec!["push".to_string(), "-u".to_string(), remote, branch.to_string()])
}

fn subject(message: &str) -> &str {
    message.lines().next().unwrap_or_default()
}

fn last_line(output: &str) -> &str {
    output.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("done").trim()
}

impl Ide {
    /// Starts a git command that may take a while.
    pub fn start_git(&mut self, title: &str, args: Vec<String>) -> Result<(), String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;
        let folders = self.vcs.root.iter().filter(|_| crate::agent_changes::changes_files(&args)).cloned().collect();
        self.start_git_job(title, folders, move |processes| run_job(processes, &root, args))
    }

    /// The same for more than one command, which change the files of the
    /// repositories `folders`.
    pub(crate) fn start_git_job(
        &mut self,
        title: &str,
        folders: Vec<String>,
        work: impl FnOnce(&dyn ProcessHost) -> Result<String, String> + Send + 'static,
    ) -> Result<(), String> {
        if let Some(running) = &self.vcs.ui.job.running {
            return Err(format!("git is busy: {running}"));
        }

        self.services.processes.find_program("git").ok_or("git is not installed")?;
        self.vcs.ui.job.running = Some(title.to_string());
        self.vcs.ui.job.folders = folders;
        self.set_status(format!("{title}\u{2026}"));
        self.spawn_git_load(move |processes, _| Loaded::Job(work(processes)));
        self.request_redraw();
        Ok(())
    }

    /// The command in the background ended: files may be others now.
    pub(crate) fn finish_git(&mut self, result: Result<String, String>) {
        let title = self.vcs.ui.job.running.take().unwrap_or_default();

        let folders = std::mem::take(&mut self.vcs.ui.job.folders);
        self.note_for_agents(&folders);
        let job = &mut self.vcs.ui.job;
        job.done += 1;
        let said = match &result {
            Ok(output) => format!("{title}: {}", last_line(output)),
            Err(message) if is_conflict(message) => {
                let then = if title == STASH { "the stash is kept" } else { "then press Continue in the Git window" };
                format!("{title} stopped at a conflict: resolve the files marked red; {then}")
            }
            Err(message) => format!("{title} failed: {}", reason(message)),
        };
        let worked = result.is_ok();
        job.result = Some(result);
        self.reload_clean_tabs();
        self.set_status(said);

        if worked {
            self.github_job_done(&title);
        }

        self.vcs_refresh();
    }

    /// Sends the commits of the branch to its remote.
    pub fn push_branch(&mut self) -> Result<(), String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;
        let (branch, follows) = (self.checked_out().to_string(), self.vcs.status.upstream.is_some());
        self.start_git_job("Push", Vec::new(), move |processes| run_job(processes, &root, push_args(processes, &root, (&branch, follows))?))
    }

    pub fn merge_branch(&mut self, branch: &str) -> Result<(), String> {
        self.start_git(&format!("Merge {branch}"), ["merge", "--no-edit", branch].map(str::to_string).to_vec())
    }

    pub fn rebase_onto(&mut self, branch: &str) -> Result<(), String> {
        self.start_git(&format!("Rebase onto {branch}"), ["rebase", branch].map(str::to_string).to_vec())
    }

    /// Goes on with the merge or rebase that stopped at a conflict.
    pub fn continue_git(&mut self) -> Result<(), String> {
        let operation = self.vcs.operation.ok_or("no merge or rebase is waiting")?;
        let conflicted = self.vcs.status.entries.iter().filter(|entry| entry.staged == aide_vcs::FileState::Conflicted).count();

        if conflicted > 0 {
            return Err(format!("{} to resolve first: open a file marked red and mark it as resolved", crate::util::count_of(conflicted, "file", "s")));
        }

        self.start_git(operation.title(), operation.continue_args())
    }

    /// Leaves out the commit a rebase stopped at.
    pub fn skip_git(&mut self) -> Result<(), String> {
        let args = self.vcs.operation.and_then(|operation| operation.skip_args()).ok_or("no rebase is waiting")?;
        self.start_git("Rebase without that commit", args)
    }

    /// Asks before giving a merge or rebase up.
    pub(crate) fn prompt_abort(&mut self) -> Result<(), String> {
        self.vcs.operation.ok_or("no merge or rebase is waiting")?;
        self.open_git_popup(PopupMode::AbortGit);
        Ok(())
    }

    pub fn abort_git(&mut self) -> Result<(), String> {
        let operation = self.vcs.operation.ok_or("no merge or rebase is waiting")?;
        self.start_git("Going back to the state before", operation.abort_args())
    }

    pub(crate) fn open_git_popup(&mut self, mode: PopupMode) {
        self.popup = Some(Popup::new(mode));
        self.focus = Focus::Popup;
        crate::commands::refresh_popup(self);
    }

    /// Puts the changes of tracked files aside; unsaved ones are saved
    /// first, so that they go along.
    pub fn stash_changes(&mut self, message: &str) -> Result<(), String> {
        crate::commands::save_all_tabs(self).map_err(|error| error.to_string())?;
        self.start_git(STASH, stash_args(message))
    }

    pub fn use_stash(&mut self, how: StashUse, index: usize) -> Result<(), String> {
        self.start_git(STASH, stash_use_args(how, index))
    }

    pub fn stashes(&self) -> Result<Vec<Stash>, String> {
        self.git(&STASH_LIST.map(str::to_string)).map(|listed| parse_stashes(&listed))
    }

    /// Lists the branches or the stashes to choose from.
    pub fn open_git_pick(&mut self, pick: GitPick) -> Result<(), String> {
        let item = |label: String, detail: String, value: String| PopupItem { label, detail, action: PopupAction::Git(pick, value) };
        let items: Vec<PopupItem> = match pick {
            GitPick::Stash(_) => self.stashes()?.into_iter().map(|stash| item(stash.message, stash.age, stash.index.to_string())).collect(),
            GitPick::Tag(how) => self.tag_items(how)?,
            _ => {
                let listed = self.git(&["branch".to_string(), "-a".to_string()])?;
                let log = pick == GitPick::Log;
                let fixed = [LogOf::Current, LogOf::All]
                    .map(|of| item(of.title().to_string(), String::new(), if of == LogOf::All { of.title().to_string() } else { String::new() }));
                let branches = parse_branches(&listed).into_iter().filter(|branch| log || !branch.current);
                fixed
                    .into_iter()
                    .filter(|_| log)
                    .chain(branches.map(|branch| item(branch.name.clone(), if branch.remote { "remote" } else { "local" }.to_string(), branch.name)))
                    .collect()
            }
        };

        if items.is_empty() {
            let none = match pick {
                GitPick::Stash(_) => "nothing is stashed",
                GitPick::Tag(_) => "there is no tag",
                _ => "there is no other branch",
            };
            return Err(none.to_string());
        }

        self.vcs.ui.choices = items;
        self.open_git_popup(PopupMode::Git(pick));
        Ok(())
    }

    /// The rows of the list, filtered by what was typed.
    pub(crate) fn git_pick_items(&self, query: &str) -> Vec<PopupItem> {
        self.vcs.ui.choices.iter().filter(|item| aide_workspace::fuzzy_score(query, &item.label).is_some()).cloned().collect()
    }

    pub(crate) fn choose_git_pick(&mut self, pick: GitPick, value: &str) -> Result<(), String> {
        match pick {
            GitPick::Merge => self.merge_branch(value),
            GitPick::Rebase => self.rebase_onto(value),
            GitPick::Log => {
                self.choose_log(value);
                Ok(())
            }
            GitPick::Tag(how) => self.choose_tag(how, value),
            GitPick::Stash(StashUse::Drop) => {
                self.vcs.ui.dropping = value.parse().map_err(|_| "no such stash")?;
                self.open_git_popup(PopupMode::DropStash);
                Ok(())
            }
            GitPick::Stash(how) => self.use_stash(how, value.parse().map_err(|_| "no such stash")?),
        }
    }

    /// Switches between a new commit and changing the last one, whose
    /// message then is the one to edit.
    pub fn toggle_amend(&mut self) -> Result<bool, String> {
        match self.vcs.ui.amend.take() {
            Some(last) if self.vcs.ui.message.as_str() == subject(&last) => self.vcs.ui.message.clear(),
            Some(_) => {}
            None => {
                let last = self.last_message()?;

                if self.vcs.ui.message.trim().is_empty() {
                    self.vcs.ui.message = subject(&last).into();
                }

                self.vcs.ui.amend = Some(last);
            }
        }

        self.dock.show("git");
        self.show_git_tab(GitTab::Changes);
        self.vcs.ui.typing = self.vcs.ui.amend.is_some();
        self.request_redraw();
        Ok(self.vcs.ui.amend.is_some())
    }

    /// The whole message of the last commit.
    fn last_message(&self) -> Result<String, String> {
        self.git(&["log", "-1", "--format=%B"].map(str::to_string)).map(|message| message.trim().to_string())
    }

    /// Changes the last commit with the line typed in the window, which
    /// stands for the first line of its message, `last`; the rest stays.
    pub(crate) fn amend_typed(&mut self, typed: &str, last: &str) -> Result<(), String> {
        self.vcs.ui.amend = None;

        if self.last_message()? != last {
            return Err("There is another last commit by now; press Amend again to change that one".to_string());
        }

        // More than one line is the whole message.
        let rest = if typed.trim().contains('\n') { "" } else { &last[subject(last).len()..] };
        let message = format!("{}{rest}", typed.trim());
        self.vcs_amend((message != last).then_some(message.as_str())).map(|_| ())
    }

    /// Puts what is staged into the last commit; without a message it
    /// keeps the one it has.
    pub fn vcs_amend(&mut self, message: Option<&str>) -> Result<String, String> {
        let status = &self.vcs.status;
        let pushed = status.upstream.is_some() && status.ahead == 0;
        let args = match message.map(str::trim).filter(|message| !message.is_empty()) {
            Some(message) => aide_vcs::amend_args(message),
            None => ["commit", "--amend", "--no-edit"].map(str::to_string).to_vec(),
        };
        let output = self.git_change(&args)?;
        let note = if pushed { " It was pushed before: the next push needs --force-with-lease in a terminal." } else { "" };
        self.set_status(format!("Changed the last commit.{note}"));
        Ok(output)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use crate::ide::Ide;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    pub fn ide(rules: &[(&str, MockRun)], files: &[(&str, &str)]) -> (Ide, Arc<MockProcessHost>) {
        ide_on(MockProcessHost::new(), rules, files)
    }

    /// The same on a computer with more programs than git.
    pub fn ide_on(host: MockProcessHost, rules: &[(&str, MockRun)], files: &[(&str, &str)]) -> (Ide, Arc<MockProcessHost>) {
        let base = host.installed("git").on("git rev-parse", MockRun::ok("/w\n/w/.git\n"));
        let git = rules.iter().fold(base, |git, (command, run)| git.on(command, run.clone()));
        let git = Arc::new(git.on("git diff", MockRun::ok("")));
        let fs = files.iter().fold(MemoryFs::new().with_file("/w/a.txt", "one\n"), |fs, (path, text)| fs.with_file(path, text));
        let mut services = test_services_with(fs, MockProcessHost::new());
        services.processes = git.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.vcs_refresh();
        ide.tick();
        (ide, git)
    }

    pub fn ran(git: &MockProcessHost, command: &str) -> bool {
        git.displayed_runs().iter().any(|run| run == command)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{ide, ran};
    use super::*;
    use aide_process::MockRun;

    #[test]
    fn a_branch_is_chosen_and_merged_in_the_background() {
        let rules = [
            ("git status", MockRun::ok("## main\n")),
            ("git branch -a", MockRun::ok("* main\n  topic\n  remotes/origin/main\n")),
            ("git merge", MockRun::ok("Updating a..b\n 1 file changed\n")),
        ];
        let (mut ide, git) = ide(&rules, &[]);
        ide.open_git_pick(GitPick::Merge).unwrap();
        let labels: Vec<String> = ide.popup.as_ref().unwrap().items.iter().map(|item| item.label.clone()).collect();
        assert_eq!(labels, ["topic", "origin/main"], "not the current one");
        ide.choose_popup_item();
        assert_eq!(ide.vcs.ui.job.running.as_deref(), Some("Merge topic"));
        assert!(ide.rebase_onto("x").unwrap_err().contains("busy"));
        ide.tick();
        assert!(ran(&git, "git merge --no-edit topic") && ide.vcs.ui.job.running.is_none());
        assert_eq!(ide.status, "Merge topic: 1 file changed");
    }

    const TRUNK: &str = "refs/remotes/origin/HEAD\tc0\trefs/remotes/origin/main\t\t\n";

    /// What git is asked to do to push a branch that is in this state.
    fn pushes(status: &str, refs: &str, settings: &str) -> String {
        let refs = format!("{refs}{TRUNK}");
        let rules = [
            ("git status", MockRun::ok(status)),
            ("git for-each-ref", MockRun::ok(&refs)),
            ("git config push.default", MockRun::ok(settings)),
            ("git remote", MockRun::ok("mine\norigin\n")),
            ("git push", MockRun::ok("")),
        ];
        let (mut ide, git) = ide(&rules, &[]);
        ide.push_branch().unwrap();
        ide.tick();
        let runs = git.displayed_runs();
        runs.into_iter().find(|run| run.starts_with("git push")).unwrap_or_else(|| ide.status.clone())
    }

    #[test]
    fn a_branch_that_is_on_no_remote_yet_is_created_there() {
        let pushed = "refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/topic\nrefs/remotes/origin/topic\tc0\t\t\t\n";
        assert_eq!(pushes("## topic...origin/topic [ahead 1]\n", pushed, ""), "git push");
        assert_eq!(pushes("## topic\n", "refs/heads/topic\tc1\t\t\t\n", ""), "git push -u origin topic");
        assert_eq!(pushes("## topic\n", "refs/heads/topic\tc1\t\tmine\t\n", ""), "git push -u mine topic", "the remote that is set for it");
        // Made from the main branch, which it follows since.
        let follows = "refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/main\n";
        assert_eq!(pushes("## topic...origin/main [ahead 1]\n", follows, ""), "git push -u origin topic");
        assert_eq!(pushes("## topic...origin/main [ahead 1]\n", follows, "upstream\n"), "git push", "as the user wants it");
        assert_eq!(pushes("## HEAD (no branch)\n", "", ""), "git push", "git says what is wrong");
    }

    #[test]
    fn without_a_remote_there_is_nowhere_to_push_to() {
        let rules = [("git status", MockRun::ok("## main\n")), ("git for-each-ref", MockRun::ok("")), ("git remote", MockRun::ok(""))];
        let (mut ide, git) = ide(&rules, &[]);
        ide.push_branch().unwrap();
        ide.tick();
        assert!(ide.status.starts_with("Push failed: there is no remote to push to") && !ran(&git, "git push"), "{}", ide.status);
    }

    #[test]
    fn a_rebase_that_stopped_goes_on_once_nothing_is_conflicted() {
        let waiting = [("/w/.git/rebase-merge/done", "")];
        let rules = [("git status", MockRun::ok("## HEAD (no branch)\nUU a.txt\n")), ("git rebase", MockRun::ok(""))];
        let (mut stuck, _) = ide(&rules, &waiting);
        assert_eq!(stuck.vcs.operation, Some(aide_vcs::Operation::Rebase));
        assert!(stuck.vcs_branch_label().unwrap().ends_with("(rebasing)"));
        assert!(stuck.continue_git().unwrap_err().starts_with("1 file to resolve first"));
        let rules = [("git status", MockRun::ok("## HEAD (no branch)\nM  a.txt\n")), ("git -c", MockRun::failing("error: could not apply abc", 1))];
        let (mut ready, git) = ide(&rules, &waiting);
        ready.continue_git().unwrap();
        ready.tick();
        assert!(ran(&git, "git -c core.editor=true rebase --continue"));
        assert!(ready.status.contains("stopped at a conflict"), "{}", ready.status);
        ready.prompt_abort().unwrap();
        assert_eq!(ready.popup.as_ref().map(|popup| popup.mode), Some(PopupMode::AbortGit));
    }

    #[test]
    fn unsaved_changes_are_saved_before_they_are_stashed() {
        let rules = [
            ("git status", MockRun::ok("## main\n M a.txt\n")),
            ("git stash list", MockRun::ok("1 hour ago\tOn main: half\n")),
            ("git stash", MockRun::ok("Saved working directory\n")),
        ];
        let (mut ide, git) = ide(&rules, &[]);
        ide.open_file("/w/a.txt").unwrap();
        ide.edit(aide_editor::EditorAction::Insert("new ".into()));
        ide.stash_changes("half").unwrap();
        ide.tick();
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "new one\n");
        assert!(ran(&git, "git stash push -m half"));
        ide.open_git_pick(GitPick::Stash(StashUse::Pop)).unwrap();
        ide.choose_popup_item();
        ide.tick();
        assert!(ran(&git, "git stash pop stash@{0}"));
    }

    #[test]
    fn amending_starts_from_the_last_message() {
        let rules = [
            ("git status", MockRun::ok("## main...origin/main\nM  a.txt\n")),
            ("git log -1", MockRun::ok("Fix the parser\n\nIt lost lines.\n")),
            ("git commit", MockRun::ok("[main abc] Fix\n")),
        ];
        let (mut ide, git) = ide(&rules, &[]);
        assert!(ide.toggle_amend().unwrap());
        assert_eq!(ide.vcs.ui.message.as_str(), "Fix the parser");
        assert!(!ide.toggle_amend().unwrap());
        assert!(ide.vcs.ui.message.is_empty(), "a message that was not touched goes again");
        ide.toggle_amend().unwrap();
        ide.commit_typed().unwrap();
        assert!(ran(&git, "git commit --amend --no-edit") && ide.vcs.ui.amend.is_none());
        ide.toggle_amend().unwrap();
        ide.vcs.ui.message = "Fix it".into();
        ide.commit_typed().unwrap();
        assert!(ran(&git, "git commit --amend -m \"Fix it\n\nIt lost lines.\""), "the rest of the message stays");
        assert!(ide.status.contains("was pushed before"));
    }
}
