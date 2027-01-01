//! What the GitHub tab lists and what can be done there.

use super::log::{read_log, JobLog, LogRequest, READING};
use super::{Followed, Picked, Trouble};
use crate::git::{GitPane, GitTab, Loaded};
use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use crate::util::{count_of, reveal, rows_in};
use aide_vcs::{rerun_args, CiCheck, CiState, GitHubReport};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::mpsc::{channel, Receiver};

const RERUN: &str = "Re-run Failed Checks";

/// A row of the list on the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHubRow {
    /// The pull request of the branch, or that there is none.
    Pull,
    /// The workflow that the check with this number, and some after it,
    /// belong to.
    Group(usize),
    Check(usize),
}

fn line(text: impl Into<String>, tone: Tone) -> PanelLine {
    PanelLine { text: text.into(), tone, location: None }
}

/// Why there is no log to read.
fn note_of(check: &CiCheck) -> Option<&'static str> {
    match check.state {
        _ if check.has_log() => None,
        CiState::Running => Some("The log is there once the job has ended"),
        CiState::Skipped => Some("Nothing was run"),
        _ => Some("This check has no log here: its page on GitHub tells more"),
    }
}

impl Ide {
    fn github_report(&self) -> Option<&GitHubReport> {
        self.github_here().and_then(|entry| entry.report.as_ref())
    }

    /// Whether the branch is one that a pull request can be made of: the
    /// main one is when it is that of a fork.
    fn is_topic(&self, report: &GitHubReport) -> bool {
        let question = self.github_here().and_then(|entry| entry.question.as_ref());
        let of_fork = question.is_some_and(|question| question.head != question.base);
        let branch = self.checked_out();
        report.pull.is_some() || !branch.is_empty() && (of_fork || branch != report.default_branch)
    }

    /// The rows on the left: the pull request, then each workflow with
    /// its checks.
    pub(crate) fn github_rows(&self) -> Vec<GitHubRow> {
        let Some(report) = self.github_report() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        rows.extend(self.is_topic(report).then_some(GitHubRow::Pull));

        for (index, check) in report.checks.iter().enumerate() {
            if index == 0 || report.checks[index - 1].group != check.group {
                rows.push(GitHubRow::Group(index));
            }

            rows.push(GitHubRow::Check(index));
        }

        rows
    }

    /// The selected row: what the user selected, or else the first check
    /// that did not pass.
    pub(crate) fn github_selected(&self) -> Option<usize> {
        let (rows, checks) = (self.github_rows(), &self.github_report()?.checks);
        let is_picked = |row: &GitHubRow| match (row, &self.vcs.ui.github.picked) {
            (GitHubRow::Pull, Some(Picked::Pull)) => true,
            (GitHubRow::Check(index), Some(Picked::Check { group, name })) => (&checks[*index].group, &checks[*index].name) == (group, name),
            _ => false,
        };
        let worst = (0..checks.len()).min_by_key(|index| (checks[*index].state, *index));
        let first = rows.iter().position(|row| worst.is_some_and(|worst| *row == GitHubRow::Check(worst)));
        rows.iter().position(is_picked).or(first).or((!rows.is_empty()).then_some(0))
    }

    /// The check that is selected.
    pub(crate) fn selected_check(&self) -> Option<&CiCheck> {
        match self.github_rows()[self.github_selected()?] {
            GitHubRow::Check(index) => self.github_report()?.checks.get(index),
            _ => None,
        }
    }

    pub(crate) fn select_github_row(&mut self, index: usize) {
        self.focus_git(GitPane::List);
        let checks = self.github_report().map(|report| report.checks.as_slice()).unwrap_or_default();
        let picked = match self.github_rows().get(index) {
            Some(GitHubRow::Pull) => Picked::Pull,
            Some(GitHubRow::Group(at) | GitHubRow::Check(at)) => Picked::Check { group: checks[*at].group.clone(), name: checks[*at].name.clone() },
            None => return,
        };
        self.vcs.ui.github.picked = Some(picked);
        self.vcs.ui.github.asks = false;
        let (row, visible) = (self.github_selected().unwrap_or(index), rows_in(self.vcs.ui.rects.list, self.metrics.row));
        let ui = &mut self.vcs.ui;
        ui.list_scroll = reveal(ui.list_scroll, row, visible);
        self.show_github_log();
    }

    /// A press on a row selects it, two open its page.
    pub(crate) fn click_github_row(&mut self, index: usize, clicks: u8) {
        self.select_github_row(index);

        if clicks >= 2 {
            let done = self.open_on_github();
            self.status_of(done);
        }
    }

    /// Up and Down: the next row that is no heading.
    pub(crate) fn move_github_selection(&mut self, delta: isize) {
        let rows = self.github_rows();
        let places: Vec<usize> = (0..rows.len()).filter(|index| !matches!(rows[*index], GitHubRow::Group(_))).collect();
        let now = self.github_selected().and_then(|row| places.iter().position(|place| *place == row)).unwrap_or(0);

        if let Some(row) = places.get((now as isize + delta).clamp(0, (places.len() as isize - 1).max(0)) as usize) {
            self.select_github_row(*row);
        }
    }

    /// What the tab needs: an answer about the branch that is checked out,
    /// a fresh one each time the tab comes into view, and the log of the
    /// selected check.
    pub(crate) fn sync_github(&mut self, shown: bool) {
        let seen = std::mem::replace(&mut self.vcs.ui.github.seen, shown);

        if !shown {
            return;
        }

        if !seen || self.github_here().is_none() {
            self.revisit_github();
        }

        self.sync_job_log();
    }

    /// How to read the log of a check, when it has one.
    fn log_request(&self, check: &CiCheck) -> Option<LogRequest> {
        let (job, repository) = check.job.zip(check.repository()).filter(|_| check.has_log())?;
        let files = self.workspace.as_ref()?.index.snapshot();
        Some(LogRequest { root: self.vcs.root.clone()?, files, repository: repository.to_string(), job, state: check.state })
    }

    /// Reads the log of the selected check, unless it is the one shown.
    pub(crate) fn sync_job_log(&mut self) {
        let check = self.selected_check().filter(|check| !self.vcs.ui.github.log.is_of(check));
        let Some(request) = check.and_then(|check| self.log_request(check)) else {
            return;
        };
        let of = Some((request.job, request.state));
        self.vcs.ui.github.log = JobLog { of, note: READING.to_string(), ..JobLog::default() };
        self.spawn_git_load(move |processes, _| Loaded::JobLog(read_log(processes, &request)));
    }

    /// Reads the log of the check called `name`, or of the first that
    /// failed, for a tool: its name, and where the log will come.
    pub(crate) fn fetch_job_log(&self, name: Option<&str>) -> Result<(String, Receiver<JobLog>), String> {
        let report = self.github_report().ok_or("GitHub was not asked about this branch yet: call `github.status`")?;
        let fits = |check: &&CiCheck| name.map_or(check.state == CiState::Failed, |name| check.name == name);
        let check = report.checks.iter().find(fits).ok_or_else(|| match name {
            Some(name) => format!("there is no check called `{name}`"),
            None => "no check failed".to_string(),
        })?;
        let request = self.log_request(check).ok_or_else(|| note_of(check).unwrap_or("no folder is open").to_string())?;
        let (outbox, inbox) = channel();
        let (processes, waker) = (self.services.processes.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(read_log(processes.as_ref(), &request));
            waker();
        }));
        Ok((check.name.clone(), inbox))
    }

    /// Takes a log, unless another one is wanted by now.
    pub(crate) fn take_job_log(&mut self, log: JobLog) {
        if self.vcs.ui.github.log.of == log.of {
            self.vcs.ui.github.log = log;
            self.show_github_log();

            if std::mem::take(&mut self.vcs.ui.github.asks) {
                self.write_question(Ide::ask_about_check);
            }
        }
    }

    /// Scrolls the log to the first error.
    pub(crate) fn show_github_log(&mut self) {
        self.drop_panel_selection("git");

        if self.vcs.ui.tab == GitTab::GitHub {
            let half = rows_in(self.vcs.ui.rects.content, self.metrics.line) / 2;
            let error = self.selected_check().and(self.vcs.ui.github.log.error).unwrap_or(0);
            self.vcs.ui.content_scroll = error.saturating_sub(half);
        }
    }

    /// Whether the window has the tab: until it is known that no remote
    /// is on GitHub.
    pub(crate) fn may_be_on_github(&self) -> bool {
        let elsewhere = self.github_here().is_some_and(|entry| entry.trouble == Some(Trouble::Elsewhere));
        self.vcs.root.is_some() && !elsewhere || self.vcs.ui.tab == GitTab::GitHub
    }

    /// Whether the tab has a list, and not only something to say.
    pub(crate) fn github_has_list(&self) -> bool {
        self.github_report().is_some()
    }

    /// Why there is nothing to list, and what helps.
    fn github_notes(&self) -> Vec<PanelLine> {
        let dim = |text: &str| line(text, Tone::Dim);

        let Some(entry) = self.github_here() else {
            return match self.vcs.root {
                _ if !self.is_trusted() => vec![dim("GitHub is not asked before you trust this folder")],
                None => vec![dim("This folder is not in a git repository")],
                Some(_) => vec![dim("GitHub was not asked yet: press Refresh")],
            };
        };
        let Some(trouble) = &entry.trouble else {
            return vec![dim("Asking GitHub\u{2026}")];
        };
        let help: &[&str] = match trouble {
            Trouble::NoProgram(true) => &["Press Install GitHub CLI, then sign in with it once."],
            Trouble::NoProgram(false) => &["Get it from https://cli.github.com, then sign in with it once."],
            Trouble::SignedOut => &["Press Sign In: the program asks for what it needs in a terminal tab. AIDE never sees your password or key."],
            _ => &[],
        };
        [line(trouble.text(), Tone::Warning)].into_iter().chain(help.iter().map(|text| dim(text))).collect()
    }

    /// The pull request in words.
    fn pull_lines(&self, entry: &Followed, report: &GitHubReport) -> Vec<PanelLine> {
        let branch = self.checked_out();

        match &report.pull {
            Some(pull) => vec![
                line(format!("#{} {}", pull.number, pull.title), Tone::Normal),
                line(format!("{branch} into {}", pull.base), Tone::Dim),
                line(pull.note(), if pull.conflicts { Tone::Error } else { Tone::Warning }),
                line(report.summary(), if report.state() == Some(CiState::Failed) { Tone::Error } else { Tone::Dim }),
                line(pull.url.clone(), Tone::Dim),
            ],
            None if entry.question.as_ref().is_some_and(|question| question.branch.is_none()) => {
                vec![line(format!("{branch} is not on GitHub yet. Create Pull Request pushes it first."), Tone::Dim)]
            }
            None => vec![line(format!("There is no open pull request of {branch}."), Tone::Dim)],
        }
    }

    /// The text on the right: the log of the selected check, the pull
    /// request, or why there is nothing.
    pub(crate) fn github_lines(&self) -> Cow<'_, [PanelLine]> {
        let Some((entry, report)) = self.github_here().and_then(|entry| Some((entry, entry.report.as_ref()?))) else {
            return Cow::Owned(self.github_notes());
        };
        let log = &self.vcs.ui.github.log;

        match self.selected_check() {
            Some(check) => match note_of(check) {
                Some(note) => Cow::Owned(vec![line(note, Tone::Dim)]),
                None if log.lines.is_empty() => Cow::Owned(vec![line(log.note.clone(), Tone::Dim)]),
                None => Cow::Borrowed(&log.lines),
            },
            None if self.github_rows().is_empty() => Cow::Owned(vec![line(self.why_no_checks(report), Tone::Dim)]),
            None => Cow::Owned(self.pull_lines(entry, report)),
        }
    }

    fn why_no_checks(&self, report: &GitHubReport) -> &'static str {
        match report.known {
            true => "Nothing checks the commits of this repository",
            false => "GitHub does not have this commit yet: push it first",
        }
    }

    /// The buttons of the tab: label, command, and whether it can be
    /// pressed.
    pub(crate) fn github_buttons(&self) -> Vec<(&'static str, &'static str, bool)> {
        let refresh = ("Refresh", "github.refresh", self.vcs.root.is_some());
        let helps = match self.github_here().and_then(|entry| entry.trouble.as_ref()) {
            Some(Trouble::NoProgram(installer)) => Some(("Install GitHub CLI", "github.install", *installer)),
            Some(Trouble::SignedOut) => Some(("Sign In...", "github.sign_in", true)),
            _ => None,
        };
        let Some(report) = self.github_report().filter(|_| helps.is_none()) else {
            return [refresh].into_iter().chain(helps).collect();
        };
        let pull = match report.pull {
            Some(_) => ("Open Pull Request", "github.open_pull_request", true),
            None => ("Create Pull Request...", "github.create_pull_request_prompt", self.is_topic(report)),
        };
        let failed = self.check_failed();
        let rerun = ("Re-run Failed", "github.rerun_failed", !self.failed_runs().is_empty());
        vec![refresh, pull, rerun, ("Ask Agent", "agent.ask_about_check", failed), ("Open on GitHub", "github.open", true)]
    }

    /// Whether the selected check is one that failed.
    pub(crate) fn check_failed(&self) -> bool {
        self.selected_check().is_some_and(|check| check.state == CiState::Failed)
    }

    /// How the checks of the branch stand, for the status bar.
    pub(crate) fn github_mark(&self) -> Option<(CiState, &'static str)> {
        let state = self.github_report()?.state()?;
        let text = match state {
            CiState::Failed => "CI failed",
            CiState::Running => "CI running",
            CiState::Passed | CiState::Skipped => "CI passed",
        };
        Some((state, text))
    }

    /// Opens the page of the selected row: of the check, of the pull
    /// request, or of the commit.
    pub fn open_on_github(&mut self) -> Result<(), String> {
        let entry = self.github_here().ok_or("GitHub was not asked about this branch yet")?;
        let question = entry.question.as_ref().ok_or_else(|| entry.trouble.as_ref().map_or_else(|| "GitHub did not answer yet".to_string(), Trouble::text))?;
        let check = self.selected_check().map(|check| check.url.clone()).filter(|url| !url.is_empty());
        let pull = entry.report.as_ref().and_then(|report| report.pull.as_ref()).map(|pull| pull.url.clone());
        let page = check.or(pull).unwrap_or_else(|| question.commit_url());
        self.services.system.open_url(&page)
    }

    pub fn open_pull_request(&mut self) -> Result<(), String> {
        let pull = self.github_report().and_then(|report| report.pull.as_ref()).ok_or("there is no pull request of this branch")?;
        self.services.system.open_url(&pull.url)
    }

    /// The runs that have failed jobs, each with its repository.
    fn failed_runs(&self) -> BTreeSet<(String, u64)> {
        let checks = self.github_report().map(|report| report.checks.as_slice()).unwrap_or_default();
        let is_running = |run: u64| checks.iter().any(|check| check.run == Some(run) && check.state == CiState::Running);
        let failed = checks.iter().filter(|check| check.state == CiState::Failed);
        failed.filter_map(|check| Some((check.repository()?.to_string(), check.run.filter(|run| !is_running(*run))?))).collect()
    }

    /// Has GitHub run the failed jobs again.
    pub fn rerun_failed_checks(&mut self) -> Result<(), String> {
        let runs = self.failed_runs();

        if runs.is_empty() {
            return Err("no check of a run that has ended failed".to_string());
        }

        let root = self.vcs.root.clone().ok_or("this folder is not in a git repository")?;
        self.start_git_job(RERUN, Vec::new(), move |processes| {
            for (repository, run) in &runs {
                super::ask::run_gh(processes, &root, rerun_args(repository, *run), None).map_err(|trouble| trouble.text())?;
            }

            Ok(format!("{} started again", count_of(runs.len(), "run", "s")))
        })
    }

    /// The job `title` ended well: when it changed something on GitHub,
    /// that starts checks.
    pub(crate) fn github_job_done(&mut self, title: &str) {
        if title == super::PULL_JOB {
            self.vcs.ui.github.draft = None;
        }

        if [RERUN, super::PULL_JOB].contains(&title) {
            self.follow_again();
        }
    }

    /// Installs the program of GitHub.
    pub fn install_github(&mut self) -> Result<(), String> {
        self.install_tools(Some("gh")).map(|_| ())
    }

    /// Opens a terminal in which the program of GitHub signs the user in.
    pub fn sign_in_to_github(&mut self) -> Result<(), String> {
        self.services.processes.find_program("gh").ok_or_else(|| Trouble::NoProgram(false).text())?;
        let host = self.github_here().and_then(|entry| entry.question.as_ref()).map(|question| question.base.host.clone());
        let to = host.iter().flat_map(|host| ["--hostname", host.as_str()]);
        self.open_program_tab("gh", &["auth", "login"].into_iter().chain(to).collect::<Vec<_>>())
    }

    /// Shows the tab.
    pub fn show_github(&mut self) {
        self.dock.show("git");
        self.show_git_tab(GitTab::GitHub);
        self.request_redraw();
    }
}
