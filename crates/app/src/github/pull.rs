//! Makes a pull request of the branch: the dialog, what it starts from,
//! and the commands that push the commits and open it.

use super::ask::{run_gh, Survey};
use super::Trouble;
use crate::form::{Field, Form, FormButton, FormEvent, FormKind, Suggestion};
use crate::git::{run_job, Loaded};
use crate::ide::Ide;
use crate::util::count_of;
use crate::vcs::run_git;
use aide_process::ProcessHost;
use aide_vcs::{pull_args, pull_text, PullText, RemoteBranch, PULL_LOG};
use aide_workspace::FileSystem;

/// What the job is called that makes a pull request.
pub(crate) const PULL_JOB: &str = "Create Pull Request";
/// Commits that are listed in the description.
const MOST_COMMITS: &str = "50";
/// Lines of the field for the description.
const BODY_ROWS: usize = 10;

/// What a pull request says and where it goes. What is missing is taken
/// from the commits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullRequest {
    pub title: Option<String>,
    pub body: Option<String>,
    /// The branch it is to be merged into.
    pub base: Option<String>,
    pub draft: bool,
}

/// What is known about a branch before a pull request is made of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct PullPlan {
    branch: String,
    /// What the commits say, or the template of the repository.
    text: PullText,
    /// Where it goes, and the other branches there; the first may be
    /// empty when nothing tells which one is the main one.
    base: String,
    bases: Vec<String>,
    /// How many commits it has, when git could tell, and the repository
    /// that gets them.
    commits: Option<usize>,
    repository: String,
    /// Arguments of git that push the commits that are not there yet.
    push: Option<Vec<String>>,
}

/// What was found out for the dialog.
pub(crate) struct PullAnswer {
    /// The dialog is to be opened, and not only brought up to date.
    opens: bool,
    plan: Result<PullPlan, String>,
}

/// The pull request being written: what it starts from, and what the
/// user made of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Draft {
    plan: PullPlan,
    typed: PullRequest,
    /// Another branch to merge into that is being looked at.
    asked: Option<String>,
}

/// Where the background work reads from.
type Host<'a> = (&'a dyn ProcessHost, &'a dyn FileSystem);

/// The text that descriptions are to start from in this repository.
fn template_of(fs: &dyn FileSystem, root: &str) -> Option<String> {
    let folders = [format!("{root}/.github"), root.to_string(), format!("{root}/docs")];
    let is_template = |name: &String| name.eq_ignore_ascii_case("pull_request_template.md");
    folders.iter().find_map(|folder| {
        let name = fs.read_dir(folder).ok()?.into_iter().find(is_template)?;
        fs.read_to_string(&format!("{folder}/{name}")).ok().map(|text| text.replace('\r', ""))
    })
}

/// The branches of a remote that git knows.
fn branches_of(processes: &dyn ProcessHost, root: &str, remote: &str) -> Result<Vec<String>, String> {
    let prefix = format!("refs/remotes/{remote}/");
    let args = ["for-each-ref".to_string(), "--format=%(refname)".to_string(), prefix.clone()];
    let listing = run_git(processes, root, &args)?;
    let names = listing.lines().filter_map(|name| name.trim().strip_prefix(&prefix));
    Ok(names.filter(|name| *name != "HEAD").map(str::to_string).collect())
}

/// What the commits say that are in no branch of the remote yet: their
/// number too, when git knows the branch they go into.
fn commits_of(processes: &dyn ProcessHost, root: &str, target: &str) -> Option<(usize, String)> {
    let range = format!("{target}..HEAD");
    let args: Vec<String> = PULL_LOG.into_iter().chain(["-n", MOST_COMMITS, range.as_str()]).map(str::to_string).collect();
    run_git(processes, root, &args).ok().map(|log| (log.matches('\u{1e}').count(), log))
}

/// How the commits that are not on GitHub yet get there.
fn push_of(survey: &Survey, branch: &str) -> Option<Vec<String>> {
    let args = match survey.pushed() {
        Some(RemoteBranch { commit: Some(commit), .. }) if *commit == survey.tracking.commit => return None,
        Some(pushed) => vec!["push".to_string(), pushed.remote.clone(), format!("{branch}:{}", pushed.name)],
        None => vec!["push".to_string(), "-u".to_string(), survey.head().name.clone(), branch.to_string()],
    };
    Some(args)
}

impl PullPlan {
    /// Looks at the branch; it goes into `base`, or else into the main one.
    fn of((processes, fs): Host, root: &str, branch: &str, base: Option<String>) -> Result<Self, String> {
        let survey = Survey::of(processes, root, branch).map_err(|trouble| trouble.text())?;
        let (remote, repository) = (survey.base().name.as_str(), &survey.base().repository);
        let mut bases = branches_of(processes, root, remote)?;
        let usual = || ["main", "master"].into_iter().find(|name| bases.iter().any(|base| base == name));
        let base = base.or_else(|| survey.tracking.trunk_of(remote).or_else(usual).map(str::to_string)).unwrap_or_default();

        // The main branch of a fork can go into that of the original.
        if survey.head().repository == *repository {
            bases.retain(|name| name != branch);

            if base == branch {
                return Err(format!("pull requests go into {branch}: create a branch for your commits first (Git: Checkout Branch, with + before its name)"));
            }
        }

        let commits = commits_of(processes, root, &format!("{remote}/{base}")).filter(|_| !base.is_empty());
        let mut text = pull_text(commits.as_ref().map(|(_, log)| log.as_str()).unwrap_or_default(), branch);
        text.body = template_of(fs, root).unwrap_or(text.body);
        Ok(Self {
            branch: branch.to_string(),
            text,
            base,
            commits: commits.map(|(count, _)| count),
            repository: format!("{}/{}", repository.owner, repository.name),
            push: push_of(&survey, branch),
            bases,
        })
    }

    /// What the pull request will have in it.
    fn note(&self, changed_files: usize) -> String {
        let commits = match self.commits {
            None => "The commits".to_string(),
            Some(0) => "No new commits".to_string(),
            Some(count) if count.to_string() == MOST_COMMITS => format!("{count} or more commits"),
            Some(count) => count_of(count, "commit", "s"),
        };
        let push = if self.push.is_some() { ", pushed first" } else { "" };
        let left = if changed_files == 0 { String::new() } else { format!("; {} not in a commit yet", count_of(changed_files, "changed file", "s")) };
        format!("{commits} of {} to {}{push}{left}", self.branch, self.repository)
    }
}

/// Pushes what is missing and opens the pull request; returns its address.
fn make_pull((processes, fs): Host, root: &str, branch: &str, wish: PullRequest) -> Result<String, String> {
    let plan = PullPlan::of((processes, fs), root, branch, wish.base.filter(|base| !base.is_empty()))?;

    if plan.base.is_empty() {
        return Err("name the branch it is to be merged into".to_string());
    }

    if let Some(push) = plan.push {
        run_job(processes, root, push)?;
    }

    let title = wish.title.filter(|title| !title.trim().is_empty()).unwrap_or(plan.text.title);
    let body = wish.body.unwrap_or(plan.text.body);
    run_gh(processes, root, pull_args(title.trim(), &plan.base, wish.draft), Some(body)).map_err(|trouble| trouble.text())
}

impl Draft {
    /// The rows of the dialog: what the user typed, or else what the
    /// commits say.
    fn fields(&self) -> Vec<Field> {
        let (plan, typed) = (&self.plan, &self.typed);
        let bases = plan.bases.iter().map(|name| Suggestion::new(name, "")).collect();
        vec![
            Field::text("title", "Title", "").with(typed.title.as_ref().unwrap_or(&plan.text.title)),
            Field::text("body", "Description", "Markdown, as on the page of GitHub").of_rows(BODY_ROWS).with(typed.body.as_ref().unwrap_or(&plan.text.body)),
            Field::text("base", "Merge into", "The branch that gets the commits once the pull request is merged")
                .offering(bases)
                .with(typed.base.as_ref().unwrap_or(&plan.base)),
            Field::check("draft", "Draft", "Not ready yet: nobody is asked for a review").with(&typed.draft.to_string()),
        ]
    }

    /// Puts what the commits say into the rows that nobody typed in. The
    /// caret stays where it is in the others.
    fn refill(&self, form: &mut Form) {
        for (fresh, field) in self.fields().into_iter().zip(&mut form.fields) {
            if ["title", "body"].contains(&field.key.as_str()) && fresh.text_in() != field.text_in() {
                *field = fresh;
            }
        }
    }

    /// Notes what the form holds. What is as the commits say follows them.
    fn take(&mut self, form: &Form) {
        let differs = |value: String, usual: &str| Some(value).filter(|value| value != usual.trim());
        self.typed = PullRequest {
            title: differs(form.value("title"), &self.plan.text.title),
            body: differs(form.value("body"), &self.plan.text.body),
            base: differs(form.value("base"), &self.plan.base),
            draft: form.is_on("draft"),
        };
    }
}

impl Ide {
    /// The branch that a pull request can be made of, or why there is none.
    fn pull_branch(&self) -> Result<String, String> {
        if !self.is_trusted() {
            return Err(self.no_config(""));
        }

        self.vcs.root.as_ref().ok_or("this folder is not in a git repository")?;
        let branch = self.checked_out();

        if branch.is_empty() {
            return Err("no branch is checked out: create one for your commits first".to_string());
        }

        if self.services.processes.find_program("gh").is_none() {
            return Err(Trouble::NoProgram(false).text());
        }

        match self.github_here().and_then(|entry| entry.report.as_ref()?.pull.as_ref()) {
            Some(pull) => Err(format!("there is a pull request of {branch} already: #{} {}", pull.number, pull.title)),
            None => Ok(branch.to_string()),
        }
    }

    /// The main branch on GitHub, once that told.
    fn main_on_github(&self) -> Option<String> {
        let report = self.github_here().and_then(|entry| entry.report.as_ref())?;
        Some(report.default_branch.clone()).filter(|branch| !branch.is_empty())
    }

    /// Opens the dialog that makes a pull request of the branch.
    pub fn open_pull_prompt(&mut self) -> Result<(), String> {
        let branch = self.pull_branch()?;
        let draft = self.vcs.ui.github.draft.take().filter(|draft| draft.plan.branch == branch);
        let typed = draft.as_ref().map(|draft| draft.typed.base.clone().unwrap_or(draft.plan.base.clone())).filter(|base| !base.is_empty());
        self.vcs.ui.github.draft = draft;
        self.plan_pull(branch, typed.or(self.main_on_github()), true);
        Ok(())
    }

    fn plan_pull(&mut self, branch: String, base: Option<String>, opens: bool) {
        let root = self.vcs.root.clone().unwrap_or_default();
        self.spawn_git_load(move |processes, fs| Loaded::Pull(Box::new(PullAnswer { opens, plan: PullPlan::of((processes, fs), &root, &branch, base) })));
    }

    /// Shows the dialog, or brings the one that is open up to date.
    pub(crate) fn take_pull_plan(&mut self, answer: PullAnswer) {
        let changed = self.vcs.status.entries.len();
        let open = self.modals.form.as_mut().filter(|form| form.kind == FormKind::PullRequest);

        match (answer.plan, open) {
            (Ok(plan), Some(form)) if form.value("base") == plan.base => {
                let draft = self.vcs.ui.github.draft.get_or_insert_default();
                form.note = plan.note(changed);
                (draft.plan, draft.typed.base, draft.asked) = (plan, None, None);
                draft.refill(form);
            }
            // The user closed it, or chose another branch by now.
            (Ok(_), _) if !answer.opens => {}
            (Ok(plan), _) => self.show_pull_form(plan, changed),
            (Err(why), Some(form)) => form.error = why,
            (Err(why), None) => self.set_status(why),
        }
    }

    fn show_pull_form(&mut self, plan: PullPlan, changed: usize) {
        let mut draft = self.vcs.ui.github.draft.take().unwrap_or_default();
        (draft.plan, draft.asked) = (plan, None);
        let mut form = Form::new(FormKind::PullRequest, "Create Pull Request");
        form.set_fields(draft.fields());
        form.note = draft.plan.note(changed);
        form.buttons =
            vec![FormButton { key: "cancel", label: "Cancel", primary: false }, FormButton { key: "create", label: "Create Pull Request", primary: true }];
        self.vcs.ui.github.draft = Some(draft);
        self.show_form(form);
    }

    pub(crate) fn pull_form_event(&mut self, event: FormEvent) {
        match event {
            FormEvent::Changed => self.pull_form_changed(),
            FormEvent::Button("create") => self.submit_pull_form(),
            FormEvent::Button(_) => self.modals.form = None,
            _ => {}
        }
    }

    /// Keeps what was typed, also for when the dialog is closed; another
    /// branch to merge into has other commits.
    fn pull_form_changed(&mut self) {
        let ui = &mut self.vcs.ui.github;
        let Some((form, draft)) = self.modals.form.as_mut().zip(ui.draft.as_mut()) else {
            return;
        };
        (form.error, form.wrong) = (String::new(), None);
        draft.take(form);
        let base = draft.typed.base.clone().filter(|base| draft.plan.bases.contains(base));

        if base != draft.asked {
            draft.asked = base.clone();
            let branch = draft.plan.branch.clone();
            base.into_iter().for_each(|base| self.plan_pull(branch.clone(), Some(base), false));
        }
    }

    fn submit_pull_form(&mut self) {
        let plan = self.vcs.ui.github.draft.as_ref().map(|draft| &draft.plan);
        let Some((form, plan)) = self.modals.form.as_mut().zip(plan) else {
            return;
        };
        let (title, base) = (form.value("title"), form.value("base"));
        let wrong = match () {
            _ if title.is_empty() => Some(("title", "Give it a title".to_string())),
            _ if base.is_empty() => Some(("base", "Name the branch it is to be merged into".to_string())),
            _ if base == plan.base && plan.commits == Some(0) => Some(("base", format!("{} has no commits that {base} does not have", plan.branch))),
            _ => None,
        };

        if let Some((key, why)) = wrong {
            form.error = why;
            form.wrong = form.fields.iter().position(|field| field.key == key);
            return;
        }

        let wish = PullRequest { title: Some(title), body: Some(form.value("body")), base: Some(base), draft: form.is_on("draft") };

        match self.create_pull_request(wish) {
            Ok(()) => self.modals.form = None,
            Err(why) => self.modals.form.iter_mut().for_each(|form| form.error = why.clone()),
        }
    }

    /// Pushes the branch when GitHub does not have all of it, and opens a
    /// pull request of it there.
    pub fn create_pull_request(&mut self, wish: PullRequest) -> Result<(), String> {
        let (branch, root) = (self.pull_branch()?, self.vcs.root.clone().unwrap_or_default());
        let fs = self.services.fs.clone();
        let wish = PullRequest { base: wish.base.or(self.main_on_github()), ..wish };
        self.start_git_job(PULL_JOB, Vec::new(), move |processes| make_pull((processes, fs.as_ref()), &root, &branch, wish))
    }
}
