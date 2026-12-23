//! What is done with a commit of the Log tab: taking it over to the
//! current branch, undoing it, starting a branch at it, rewriting the
//! commits since.

use super::{GitPick, GitTab};
use crate::ide::Ide;
use crate::popup::PopupMode;
use aide_ui::{Key, KeyPress};
use aide_vcs::{log_args, parse_log, Commit, RebasePlan, Step};

/// Folder, inside git's own, of the instructions for a rebase.
const REBASE_FOLDER: &str = "aide-rebase";
/// The entry of the list of branches that stands for all of them.
pub const ALL_BRANCHES: &str = "All branches";

/// Which commits the Log tab lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LogOf {
    /// Those of the branch that is checked out.
    #[default]
    Current,
    All,
    Branch(String),
}

impl LogOf {
    pub fn title(&self) -> &str {
        match self {
            LogOf::Current => "Current branch",
            LogOf::All => ALL_BRANCHES,
            LogOf::Branch(branch) => branch,
        }
    }

    /// The arguments of `git log` for them.
    pub(super) fn args(&self, limit: usize) -> Vec<String> {
        let mut args = log_args(limit, None);

        match self {
            LogOf::Current => {}
            LogOf::All => args.push("--all".to_string()),
            LogOf::Branch(branch) => args.push(branch.clone()),
        }

        args
    }
}

/// The rebase being planned in the Log tab.
#[derive(Debug, Clone, Default)]
pub struct Planning {
    pub plan: RebasePlan,
    pub selected: usize,
    /// How many of the commits are on the remote already.
    pub pushed: usize,
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

impl Ide {
    /// The commit that commands act on: `hash`, or the selected one.
    pub(crate) fn commit_of(&self, hash: Option<String>) -> Result<String, String> {
        let log = &self.vcs.ui.log;
        let selected = || log.commits.get(log.selected).filter(|_| self.vcs.ui.tab == GitTab::Log).map(|commit| commit.hash.clone());
        hash.or_else(selected).ok_or_else(|| "select a commit in the Log tab of the Git tool window first".to_string())
    }

    pub(crate) fn selected_commit(&self) -> Option<&Commit> {
        let ui = &self.vcs.ui;

        match &ui.planning {
            Some(planning) => planning.plan.commits.get(planning.selected).map(|planned| &planned.commit),
            None => ui.log.commits.get(ui.log.selected),
        }
    }

    pub fn show_log_of(&mut self, of: LogOf) {
        self.vcs.ui.log.of = of;
        self.vcs.ui.log.selected = 0;
        self.dock.show("git");
        self.show_git_tab(GitTab::Log);
        self.load_git_log();
    }

    /// The commits a commit follows; a merge has more than one.
    fn parents_of(&self, hash: &str) -> Result<Vec<String>, String> {
        let listed = self.git(&strings(&["rev-list", "--parents", "--max-count=1", hash, "--"]))?;
        Ok(listed.split_whitespace().skip(1).map(str::to_string).collect())
    }

    /// `verb` with what a merge needs: which side it is compared with.
    fn commit_args(&self, verb: &[&str], hash: &str) -> Result<Vec<String>, String> {
        let merge = self.parents_of(hash)?.len() > 1;
        let side: &[&str] = if merge { &["-m", "1"] } else { &[] };
        Ok(strings(&[verb, side, &[hash]].concat()))
    }

    /// Puts what a commit changed on top of the current branch.
    pub fn cherry_pick(&mut self, hash: &str) -> Result<(), String> {
        let args = self.commit_args(&["cherry-pick"], hash)?;
        self.start_git(&format!("Cherry-pick {hash}"), args)
    }

    /// Adds a commit that undoes another.
    pub fn revert_commit(&mut self, hash: &str) -> Result<(), String> {
        let args = self.commit_args(&["revert", "--no-edit"], hash)?;
        self.start_git(&format!("Revert {hash}"), args)
    }

    /// Asks for the name of a branch that starts at a commit.
    pub fn ask_branch_at(&mut self, hash: Option<String>) -> Result<(), String> {
        self.vcs.ui.branch_at = Some(self.commit_of(hash)?);
        self.open_git_popup(PopupMode::NewBranch);
        Ok(())
    }

    pub(crate) fn finish_branch_at(&mut self, name: &str) -> Result<(), String> {
        let hash = self.vcs.ui.branch_at.take().ok_or("no commit was chosen")?;
        self.branch_at(name, &hash)
    }

    /// Creates a branch at a commit and switches to it.
    pub fn branch_at(&mut self, name: &str, hash: &str) -> Result<(), String> {
        let name = name.trim();

        if name.is_empty() {
            return Err("a branch needs a name".to_string());
        }

        self.git_change(&strings(&["checkout", "-b", name, hash]))?;
        self.vcs.ui.log.of = LogOf::Current;
        self.set_status(format!("Switched to the new branch {name}"));
        Ok(())
    }

    pub fn copy_commit_hash(&mut self) -> Result<(), String> {
        let short = self.selected_commit().map(|commit| commit.hash.clone()).ok_or("no commit is selected")?;
        let hash = self.git(&strings(&["rev-parse", &short])).map_or(short, |hash| hash.trim().to_string());
        self.services.clipboard.set(&hash);
        self.set_status(format!("Copied {hash}"));
        Ok(())
    }

    /// Lists the commits from `hash` to the last one, to say what becomes
    /// of each.
    pub fn plan_rebase(&mut self, hash: &str) -> Result<(), String> {
        if self.vcs.operation.is_some() {
            return Err("finish or abort what git waits for first".to_string());
        }

        self.git(&strings(&["merge-base", "--is-ancestor", hash, "HEAD"])).map_err(|_| format!("{hash} is not in the current branch"))?;
        let base = self.parents_of(hash)?.into_iter().next();
        let range = base.as_ref().map_or("HEAD".to_string(), |base| format!("{base}..HEAD"));
        let merges = self.git(&strings(&["rev-list", "--merges", "--count", &range]))?;

        if merges.trim() != "0" {
            return Err("there is a merge among those commits, which a rebase would take apart; start at a later one".to_string());
        }

        let listed = self.git(&strings(&["log", "--reverse", aide_vcs::LOG_FORMAT, "--date=short", &range]))?;
        let plan = RebasePlan::new(base, parse_log(&listed));
        let status = &self.vcs.status;
        let ahead = if status.upstream.is_some() { status.ahead } else { usize::MAX };
        let pushed = plan.commits.len().saturating_sub(ahead);
        self.vcs.ui.planning = Some(Planning { plan, selected: 0, pushed });
        self.vcs.ui.list_scroll = 0;
        self.dock.show("git");
        self.show_git_tab(GitTab::Log);
        self.load_git_commit();
        Ok(())
    }

    pub fn cancel_plan(&mut self) {
        self.vcs.ui.planning = None;
        self.load_git_commit();
        self.request_redraw();
    }

    fn planning(&mut self) -> Result<&mut Planning, String> {
        self.vcs.ui.planning.as_mut().ok_or_else(|| "no rebase is being planned".to_string())
    }

    /// Decides what becomes of the selected commit of the plan.
    pub fn plan_step(&mut self, step: Step) -> Result<(), String> {
        if step == Step::Reword {
            return self.ask_reword();
        }

        let planning = self.planning()?;
        let selected = planning.selected;

        if let Some(planned) = planning.plan.commits.get_mut(selected) {
            (planned.step, planned.message) = (step, None);
        }

        self.request_redraw();
        Ok(())
    }

    /// Moves the selected commit of the plan up or down.
    pub fn plan_shift(&mut self, delta: isize) -> Result<(), String> {
        let planning = self.planning()?;
        planning.selected = planning.plan.shift(planning.selected, delta);
        let index = planning.selected;
        self.select_git_commit(index);
        Ok(())
    }

    fn message_of(&self, hash: &str) -> Result<String, String> {
        self.git(&strings(&["log", "-1", "--format=%B", hash, "--"])).map(|message| message.trim().to_string())
    }

    fn ask_reword(&mut self) -> Result<(), String> {
        let planning = self.planning()?;
        let planned = planning.plan.commits.get(planning.selected).ok_or("no commit is selected")?;
        let subject = planned.message.as_ref().and_then(|message| message.lines().next()).unwrap_or(&planned.commit.subject).to_string();
        self.open_git_popup(PopupMode::Reword);

        if let Some(popup) = &mut self.popup {
            popup.query = subject.as_str().into();
        }

        Ok(())
    }

    /// Takes the first line of the new message; the rest of the old one
    /// stays.
    pub(crate) fn finish_reword(&mut self, subject: &str) -> Result<(), String> {
        let hash = self.selected_commit().map(|commit| commit.hash.clone()).ok_or("no commit is selected")?;
        let old = self.message_of(&hash)?;
        let rest = old.split_once('\n').map(|(_, rest)| format!("\n{rest}")).unwrap_or_default();
        let subject = subject.trim();

        if subject.is_empty() {
            return Err("a commit needs a message".to_string());
        }

        let planning = self.planning()?;
        let selected = planning.selected;

        if let Some(planned) = planning.plan.commits.get_mut(selected) {
            (planned.step, planned.message) = (Step::Reword, Some(format!("{subject}{rest}")));
        }

        self.focus_git(super::GitPane::List);
        Ok(())
    }

    /// Sets the whole plan at once: the commits in their new order, each
    /// with what becomes of it.
    pub fn set_plan(&mut self, steps: Vec<(String, Step, Option<String>)>) -> Result<(), String> {
        let planning = self.planning()?;
        let mut left = planning.plan.commits.clone();
        let mut commits = Vec::new();

        for (hash, step, message) in steps {
            let index = left.iter().position(|planned| planned.commit.hash == hash).ok_or_else(|| format!("{hash} is not in the plan, or is named twice"))?;
            let mut planned = left.remove(index);
            (planned.step, planned.message) = (step, message);
            commits.push(planned);
        }

        if let Some(missing) = left.first() {
            return Err(format!("{} is missing; name every commit, with `drop` for those to leave out", missing.commit.hash));
        }

        (planning.plan.commits, planning.selected) = (commits, 0);
        self.load_git_commit();
        self.request_redraw();
        Ok(())
    }

    /// Carries the plan out.
    pub fn run_plan(&mut self) -> Result<(), String> {
        let plan = self.planning()?.plan.clone();
        plan.check()?;
        let folder = self.vcs.git_dir.as_ref().map(|dir| format!("{dir}/{REBASE_FOLDER}")).ok_or("the folder of git was not found")?;
        let todo = format!("{folder}/todo");
        let fs = &self.services.fs;
        let text = plan.todo(&folder);
        let files = plan.messages(&folder).into_iter().chain([(todo.clone(), text.as_str())]);
        fs.create_dir_all(&folder)
            .and_then(|_| files.into_iter().try_for_each(|(path, text)| fs.write(&path, text.as_bytes())))
            .map_err(|error| error.to_string())?;
        self.start_git("Interactive rebase", plan.args(&todo))?;
        self.cancel_plan();
        Ok(())
    }

    /// Keys on the list of the plan; the letters are those of git.
    pub(super) fn plan_key(&mut self, press: &KeyPress) -> bool {
        if self.vcs.ui.planning.is_none() || self.vcs.ui.tab != GitTab::Log {
            return false;
        }

        let done = match (press.key, press.modifiers.alt) {
            (Key::Up, true) => self.plan_shift(-1),
            (Key::Down, true) => self.plan_shift(1),
            _ if press.modifiers.is_command() => return false,
            (Key::Char('p'), _) => self.plan_step(Step::Pick),
            (Key::Char('r'), _) => self.plan_step(Step::Reword),
            (Key::Char('s'), _) => self.plan_step(Step::Squash),
            (Key::Char('f'), _) => self.plan_step(Step::Fixup),
            (Key::Char('d') | Key::Delete, _) => self.plan_step(Step::Drop),
            (Key::Escape, _) => {
                self.cancel_plan();
                Ok(())
            }
            _ => return false,
        };
        self.status_of(done);
        true
    }

    pub(super) fn choose_log(&mut self, value: &str) {
        let of = match value {
            "" => LogOf::Current,
            ALL_BRANCHES => LogOf::All,
            branch => LogOf::Branch(branch.to_string()),
        };
        self.show_log_of(of);
    }

    /// Lists what the Log tab can show.
    pub fn open_log_pick(&mut self) -> Result<(), String> {
        self.open_git_pick(GitPick::Log)
    }
}

#[cfg(test)]
mod tests {
    use super::super::operation::test_support::{ide, ran};
    use super::*;
    use crate::target::Target;
    use aide_process::MockRun;
    use aide_ui::Modifiers;

    const LOG: &str = "ccc3333\tAna\t2026-01-03\tThird\nbbb2222\tAna\t2026-01-02\tSecond\naaa1111\tBo\t2026-01-01\tFirst\n";
    const REVERSED: &str = "bbb2222\tAna\t2026-01-02\tSecond\nccc3333\tAna\t2026-01-03\tThird\n";

    fn rules() -> Vec<(&'static str, MockRun)> {
        vec![
            ("git status", MockRun::ok("## main...origin/main [ahead 1]\n")),
            ("git rev-list --parents --max-count=1 bbb2222", MockRun::ok("bbb2222 aaa1111\n")),
            ("git rev-list --parents --max-count=1 ccc3333", MockRun::ok("ccc3333 bbb2222 fff0000\n")),
            ("git rev-list --merges", MockRun::ok("0\n")),
            ("git merge-base", MockRun::ok("")),
            ("git log --reverse", MockRun::ok(REVERSED)),
            ("git log -1 --format=%B", MockRun::ok("Second\n\nWhy it was done.\n")),
            ("git log", MockRun::ok(LOG)),
            ("git show", MockRun::ok("commit\n")),
            ("git cherry-pick", MockRun::ok("done\n")),
            ("git revert", MockRun::ok("done\n")),
            ("git checkout", MockRun::ok("")),
            ("git branch -a", MockRun::ok("* main\n  topic\n")),
            ("git -c", MockRun::ok("Successfully rebased\n")),
        ]
    }

    fn with_log() -> (Ide, std::sync::Arc<aide_process::MockProcessHost>) {
        let (mut ide, git) = ide(&rules(), &[]);
        ide.show_log_of(LogOf::Current);
        ide.tick();
        ide.select_git_commit(1);
        (ide, git)
    }

    fn key(ide: &mut Ide, key: Key, alt: bool) {
        ide.git_key(&KeyPress { key, modifiers: Modifiers { alt, ..Modifiers::NONE }, text: None });
    }

    #[test]
    fn a_commit_is_picked_reverted_and_branched_from() {
        let (mut ide, git) = with_log();
        ide.run_command("vcs.cherry_pick", serde_json::Value::Null).unwrap();
        ide.tick();
        assert!(ran(&git, "git cherry-pick bbb2222"));
        ide.revert_commit("ccc3333").unwrap();
        ide.tick();
        assert!(ran(&git, "git revert --no-edit -m 1 ccc3333"), "a merge is undone against its first side");
        ide.ask_branch_at(None).unwrap();
        ide.finish_branch_at(" fix ").unwrap();
        assert!(ran(&git, "git checkout -b fix bbb2222"));
        ide.open_log_pick().unwrap();
        let labels: Vec<String> = ide.popup.as_ref().unwrap().items.iter().map(|item| item.label.clone()).collect();
        assert_eq!(labels, ["Current branch", ALL_BRANCHES, "main", "topic"]);
        ide.choose_log("topic");
        ide.tick();
        assert!(git.displayed_runs().iter().any(|run| run.starts_with("git log") && run.ends_with(" topic")));
    }

    #[test]
    fn a_plan_is_made_with_the_keyboard_and_carried_out() {
        let (mut ide, git) = with_log();
        ide.plan_rebase("bbb2222").unwrap();
        ide.tick();
        ide.paint();
        assert_eq!(ide.vcs.ui.planning.as_ref().map(|planning| planning.pushed), Some(1));
        assert!(ide.scene.hits.iter().any(|hit| hit.target == Target::GitPlanStep(1)));
        key(&mut ide, Key::Char('f'), false);
        assert!(ide.run_plan().unwrap_err().contains("no commit before it"));
        key(&mut ide, Key::Down, true);
        key(&mut ide, Key::Up, false);
        key(&mut ide, Key::Char('r'), false);
        assert_eq!(ide.popup.as_ref().map(|popup| popup.query.as_str()), Some("Third"));
        ide.close_popup();
        ide.finish_reword("Better").unwrap();
        ide.run_plan().unwrap();
        ide.tick();
        let read = |name: &str| ide.services.fs.read_to_string(&format!("/w/.git/aide-rebase/{name}")).unwrap();
        assert!(read("todo").starts_with("pick ccc3333 Third\nexec git commit") && read("todo").ends_with("fixup bbb2222 Second\n"), "{}", read("todo"));
        assert_eq!(read("message-0"), "Better\n\nWhy it was done.");
        assert!(git.displayed_runs().iter().any(|run| run.contains("rebase --interactive") && run.ends_with("aaa1111")));
        assert!(ide.vcs.ui.planning.is_none());
    }

    #[test]
    fn agents_set_the_whole_plan() {
        let (mut ide, _) = with_log();
        ide.plan_rebase("bbb2222").unwrap();
        let step = |hash: &str, step: Step| (hash.to_string(), step, None);
        assert!(ide.set_plan(vec![step("ccc3333", Step::Pick)]).unwrap_err().starts_with("bbb2222 is missing"));
        ide.set_plan(vec![step("ccc3333", Step::Pick), step("bbb2222", Step::Drop)]).unwrap();
        assert_eq!(ide.vcs.ui.planning.as_ref().unwrap().plan.commits[1].step, Step::Drop);
        key(&mut ide, Key::Escape, false);
        assert!(ide.vcs.ui.planning.is_none() && ide.run_plan().is_err());
    }
}
