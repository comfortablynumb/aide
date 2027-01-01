//! The GitHub tab with a scripted git and `gh`.

use crate::form::{FormEvent, FormKind};
use crate::git::test_support::{ide_on, ran};
use crate::git::GitTab;
use crate::ide::Ide;
use crate::panels::Tone;
use crate::services::{ManualClock, TestSystem};
use crate::target::Target;
use crate::test_ui::{call, click, painted, press, press_with};
use aide_process::{MockProcessHost, MockRun};
use aide_ui::{InputEvent, Key, KeyPress, Modifiers};
use serde_json::{json, Value};
use std::sync::Arc;

type Rules<'a> = &'a [(&'a str, MockRun)];

const REMOTES: &str = "origin\tgit@github.com:me/app.git (fetch)\norigin\tgit@github.com:me/app.git (push)\n";
const TRUNK: &str = "refs/remotes/origin/HEAD\tc0\trefs/remotes/origin/main\t\t\n";
const PUSHED: &str = "refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/topic\nrefs/remotes/origin/topic\tc1\t\t\t\n";
const BRANCHES: &str = "refs/remotes/origin/HEAD\nrefs/remotes/origin/main\nrefs/remotes/origin/dev\nrefs/remotes/origin/topic\n";
const LIST: &str = "git for-each-ref --format=%(refname) refs/remotes/origin/";
const ASK: &str = "gh api graphql";
const STAMP: &str = "2027-01-01T10:00:01.0000000Z";
const PULL: &str = r#"{"number":12,"title":"Topic","url":"https://github.com/me/app/pull/12","isDraft":false,"baseRefName":"main",
    "reviewDecision":"REVIEW_REQUIRED","mergeable":"MERGEABLE","headRepositoryOwner":{"login":"me"}}"#;

/// A job of the workflow CI as GitHub tells about it.
fn job(number: u64, name: &str, (status, conclusion): (&str, &str)) -> String {
    format!(
        r#"{{"__typename":"CheckRun","databaseId":{number},"name":"{name}","status":"{status}","conclusion":"{conclusion}",
        "startedAt":"2027-01-01T10:00:00Z","completedAt":"2027-01-01T10:01:05Z","detailsUrl":"https://github.com/me/app/actions/runs/5/job/{number}",
        "checkSuite":{{"status":"{status}","app":{{"name":"GitHub Actions"}},"workflowRun":{{"databaseId":5,"event":"push","workflow":{{"name":"CI"}}}}}}}}"#
    )
}

fn report(jobs: &[String], pulls: &str) -> MockRun {
    let checks = format!(r#"{{"statusCheckRollup":{{"contexts":{{"totalCount":{},"nodes":[{}]}}}}}}"#, jobs.len(), jobs.join(","));
    MockRun::ok(&format!(r#"{{"data":{{"base":{{"defaultBranchRef":{{"name":"main"}},"object":{checks},"pullRequests":{{"nodes":[{pulls}]}}}}}}}}"#))
}

/// What GitHub says of the jobs `build` and `lint`.
fn jobs(build: (&str, &str), lint: (&str, &str)) -> MockRun {
    report(&[job(7, "build", build), job(8, "lint", lint)], "")
}

const PASSED: (&str, &str) = ("COMPLETED", "SUCCESS");
const FAILED: (&str, &str) = ("COMPLETED", "FAILURE");
const RUNS: (&str, &str) = ("IN_PROGRESS", "");

fn log() -> String {
    let lines = ["##[group]cargo build --locked", "error[E0308]: mismatched types", "  --> src/lib.rs:2:5"];
    lines.map(|line| format!("build\tBuild\t{STAMP} {line}\n")).concat()
}

/// A project on the branch `topic`, which is on GitHub. The first rule
/// that fits a command tells what it prints, those of the test first.
fn project(rules: Rules) -> (Ide, Arc<MockProcessHost>) {
    let (pushed, log) = (format!("{PUSHED}{TRUNK}"), log());
    let usual = [
        ("git status", MockRun::ok("## topic...origin/topic\n")),
        ("git remote -v", MockRun::ok(REMOTES)),
        ("git remote", MockRun::ok("origin\n")),
        (LIST, MockRun::ok(BRANCHES)),
        ("git for-each-ref", MockRun::ok(&pushed)),
        ("gh run view --repo github.com/me/app --job 7 --log-failed", MockRun::ok(&log)),
        ("gh run view --repo github.com/me/app --job 8 --log", MockRun::ok(&format!("lint\tRun lint\t{STAMP} All is well\n"))),
        (ASK, jobs(FAILED, PASSED)),
    ];
    let rules: Vec<(&str, MockRun)> = rules.iter().cloned().chain(usual).collect();
    let host = MockProcessHost::new().installed("gh").on("git rev-parse --verify", MockRun::ok("c9\n"));
    ide_on(host, &rules, &[("/w/src/lib.rs", "fn one() {}\nfn two() {}\n")])
}

/// The same with the tab open and GitHub's answer there.
fn shown(rules: Rules) -> (Ide, Arc<MockProcessHost>) {
    let (mut ide, git) = project(rules);
    ide.run_command("github.show", Value::Null).unwrap();
    settle(&mut ide);
    (ide, git)
}

fn settle(ide: &mut Ide) {
    for _ in 0..4 {
        ide.tick();
    }

    ide.paint();
}

fn text(ide: &Ide) -> Vec<String> {
    ide.github_lines().iter().map(|line| line.text.clone()).collect()
}

fn count(git: &MockProcessHost, command: &str) -> usize {
    git.displayed_runs().iter().filter(|run| run.starts_with(command)).count()
}

fn clock(ide: &mut Ide) -> Arc<ManualClock> {
    let clock = Arc::new(ManualClock::default());
    ide.services.clock = clock.clone();
    clock
}

fn system(ide: &mut Ide) -> Arc<TestSystem> {
    let system = Arc::new(TestSystem::default());
    ide.services.system = system.clone();
    system
}

#[test]
fn the_tab_lists_the_checks_with_the_log_of_the_one_that_failed() {
    let (mut ide, git) = shown(&[]);
    let rows =
        ["pull-request No pull request", "ci-group CI (1 of 2 failed)", "ci-check build (failed after 1 min 5 s)", "ci-check lint (passed after 1 min 5 s)"];
    assert_eq!([painted(&ide, "pull"), painted(&ide, "ci-")].concat(), rows);
    assert_eq!(ide.github_selected(), Some(2), "the one that failed");
    assert_eq!(text(&ide), ["Step: Build", "cargo build --locked", "error[E0308]: mismatched types", "  --> src/lib.rs:2:5"]);
    let tones: Vec<Tone> = ide.github_lines().iter().map(|line| line.tone).collect();
    assert_eq!(tones, [Tone::Dim, Tone::Dim, Tone::Error, Tone::Link]);
    let asked = count(&git, ASK);
    settle(&mut ide);
    assert_eq!((count(&git, ASK), count(&git, "gh run view")), (asked, 1), "nothing is asked twice");
    // The place in the log is a link.
    click(&mut ide, Target::PanelRow { window: "git".into(), index: 3 }, 1);
    assert_eq!((ide.editors.active_document().and_then(|document| document.path.as_deref()), ide.caret_line()), (Some("/w/src/lib.rs"), 1));
}

const FAILED_BUILD: &str = "The check `build` of `CI` failed on GitHub for the commit `c1` of the branch `topic`.\n\n\
    Its log, 4 lines:\n\n```\nStep: Build\ncargo build --locked\nerror[E0308]: mismatched types\n  --> src/lib.rs:2:5\n```\n\n\
    `gh run view --repo github.com/me/app --job 7 --log-failed` prints all of it.\n\n`src/lib.rs` around line 2";

#[test]
fn the_agent_is_asked_why_a_check_failed() {
    let (mut ide, git) = shown(&[]);
    assert!(painted(&ide, "button").contains(&"button Ask Agent".to_string()));
    click(&mut ide, Target::Command("agent.ask_about_check".into()), 1);
    let question = ide.agent.input.take();
    assert!(
        question.starts_with(FAILED_BUILD) && question.contains("fn two() {}") && question.ends_with("Find out why this check failed and fix it."),
        "{question}"
    );
    // The shortcut asks about the one that is selected, here one that passed.
    ide.show_github();
    click(&mut ide, Target::GitHubRow(3), 1);
    assert_eq!(ide.window_question("git"), None, "nothing failed there");
    press_with(&mut ide, Key::Char('a'), Modifiers { alt: true, ..Modifiers::NONE });
    settle(&mut ide);
    let question = ide.agent.input.take();
    assert!(question.starts_with("The check `lint` of `CI` passed on GitHub") && question.contains("--job 8 --log` prints"), "{question}");
    assert!(question.ends_with("All is well\n```\n\n`gh run view --repo github.com/me/app --job 8 --log` prints all of it.\n\n"), "{question}");
    assert_eq!(count(&git, "gh run rerun"), 0);
}

#[test]
fn the_question_waits_for_the_log() {
    let (mut ide, _) = project(&[]);
    assert!(ide.ask_about_check().unwrap_err().starts_with("GitHub was not asked about this branch yet"));
    ide.refresh_github().unwrap();
    settle(&mut ide);
    assert!(ide.vcs.ui.github.log.lines.is_empty(), "the log is read when the tab is in view");
    ide.ask_about_check().unwrap();
    assert!(ide.is_reading_question() && ide.agent.input.is_empty() && ide.vcs.ui.tab == GitTab::GitHub);
    settle(&mut ide);
    assert!(!ide.is_reading_question() && ide.agent.input.starts_with(FAILED_BUILD), "{}", &*ide.agent.input);
    assert_eq!(ide.status, "");
}

#[test]
fn another_check_is_chosen_with_the_mouse_or_the_arrows() {
    let (mut ide, git) = shown(&[]);
    let system = system(&mut ide);
    click(&mut ide, Target::GitHubRow(3), 1);
    settle(&mut ide);
    assert_eq!((ide.github_selected(), text(&ide)), (Some(3), vec!["Step: Run lint".to_string(), "All is well".to_string()]));
    assert!(ran(&git, "gh run view --repo github.com/me/app --job 8 --log"), "no step of it failed");
    press(&mut ide, Key::Up);
    press(&mut ide, Key::Up);
    assert_eq!(ide.github_selected(), Some(0), "over the heading");
    assert_eq!(text(&ide), ["There is no open pull request of topic."]);
    press(&mut ide, Key::Enter);
    click(&mut ide, Target::GitHubRow(2), 2);
    let pages = ["https://github.com/me/app/commit/c1", "https://github.com/me/app/actions/runs/5/job/7"];
    assert_eq!(*system.opened.lock().unwrap(), pages);
}

#[test]
fn rows_of_the_log_are_selected_and_copied() {
    let (mut ide, _) = shown(&[]);
    click(&mut ide, Target::PanelRow { window: "git".into(), index: 1 }, 1);
    press_with(&mut ide, Key::Down, Modifiers { shift: true, ..Modifiers::NONE });
    ide.run_command("panel.copy", Value::Null).unwrap();
    assert_eq!(ide.services.clipboard.get().as_deref(), Some("cargo build --locked\nerror[E0308]: mismatched types"));
    click(&mut ide, Target::GitHubRow(3), 1);
    assert!(!ide.panel_has_selection("git"), "another log has other rows");
}

#[test]
fn a_push_is_followed_until_all_checks_have_ended() {
    let (mut ide, git) = project(&[("git status", MockRun::ok("## topic...origin/topic [ahead 1]\n"))]);
    let (clock, system) = (clock(&mut ide), Arc::new(TestSystem::default()));
    ide.services.system = system.clone();
    ide.handle_input(aide_ui::InputEvent::Focus(false));
    git.now(ASK, jobs(RUNS, RUNS));
    git.now("git status", MockRun::ok("## topic...origin/topic\n"));
    ide.vcs_refresh();
    settle(&mut ide);
    assert_eq!((count(&git, ASK), ide.github_wait()), (0, Some(3_000)), "the checks need a moment to start");
    clock.advance_ms(3_000);
    settle(&mut ide);
    assert_eq!((count(&git, ASK), ide.github_mark()), (1, Some((aide_vcs::CiState::Running, "CI running"))));
    git.now(ASK, jobs(RUNS, FAILED));
    clock.advance_ms(10_000);
    settle(&mut ide);
    assert_eq!((count(&git, ASK), ide.status.as_str()), (2, "CI failed on topic: lint"));
    assert_eq!(ide.github_mark().map(|(_, text)| text), Some("CI failed"));
    let (news, clicked) = system.notified.lock().unwrap().pop().expect("the user is in another program");
    assert_eq!((news.title.as_str(), news.text.as_str()), ("CI failed on topic", "w: lint"));
    clicked();
    settle(&mut ide);
    assert_eq!(ide.vcs.ui.tab, GitTab::GitHub);
    git.now(ASK, jobs(PASSED, FAILED));
    clock.advance_ms(40_000);
    settle(&mut ide);
    assert_eq!((count(&git, ASK), ide.github_wait()), (3, None), "all have ended");
    // The branch is at the commit that was asked about first.
    assert_eq!(count(&git, "git remote -v"), 1);
}

#[test]
fn the_status_bar_tells_how_the_checks_went() {
    let (mut ide, _) = shown(&[]);
    ide.show_git_tab(GitTab::Changes);
    let bar = |ide: &mut Ide| {
        ide.paint();
        (painted(ide, "status-position").concat(), painted(ide, "button").contains(&"button Checks on GitHub: CI failed".to_string()))
    };
    let (without_file, is_button) = bar(&mut ide);
    assert!(without_file.ends_with("topic    CI failed") && is_button, "{without_file}");
    ide.open_file("/w/src/lib.rs").unwrap();
    let (with_file, is_button) = bar(&mut ide);
    assert!(with_file.contains("1:1") && with_file.contains("topic    CI failed") && is_button, "{with_file}");
    click(&mut ide, Target::Command("github.show".into()), 1);
    assert_eq!(ide.vcs.ui.tab, GitTab::GitHub);
}

#[test]
fn nothing_is_followed_when_the_setting_is_off() {
    let (mut ide, git) = project(&[("git status", MockRun::ok("## topic...origin/topic [ahead 1]\n"))]);
    ide.settings.user.git.watch_ci = Some(false);
    git.now("git status", MockRun::ok("## topic...origin/topic\n"));
    ide.vcs_refresh();
    settle(&mut ide);
    assert_eq!((ide.github_wait(), ide.github_here().is_some()), (None, false));
}

#[test]
fn what_is_missing_is_offered() {
    let (mut out, git) = shown(&[(ASK, MockRun::failing("To get started with GitHub CLI, please run:  gh auth login", 4))]);
    assert_eq!(text(&out)[0], "You are not signed in to GitHub in its program, gh");
    assert!(painted(&out, "button").iter().any(|button| button.contains("Sign In...")), "{:?}", painted(&out, "button"));
    git.now("/usr/bin/gh auth login", MockRun::ok("? How would you like to authenticate"));
    out.run_command("github.sign_in", Value::Null).unwrap();
    assert!(ran(&git, "/usr/bin/gh auth login --hostname github.com"), "{:?}", git.displayed_runs());
    assert_eq!(out.dock.area(aide_ui::DockSide::Bottom).visible(), Some("terminal"));
    let elsewhere = ("git remote -v", MockRun::ok("origin\tgit@gitlab.com:me/app.git (fetch)\n"));
    let (mut other, _) = shown(&[elsewhere]);
    assert_eq!(text(&other), ["No remote of this repository is on GitHub"]);
    assert!(other.may_be_on_github());
    other.show_git_tab(GitTab::Changes);
    assert!(!other.may_be_on_github(), "the tab goes");
}

#[test]
fn without_its_program_github_is_not_asked() {
    let rules = [("git status", MockRun::ok("## topic...origin/topic\n"))];
    let (mut ide, git) = ide_on(MockProcessHost::new(), &rules, &[]);
    ide.show_github();
    settle(&mut ide);
    assert!(text(&ide)[0].ends_with("which is not installed"));
    assert_eq!((count(&git, "gh"), count(&git, "git remote")), (0, 0));
    assert!(ide.open_pull_prompt().unwrap_err().contains("not installed"));
}

#[test]
fn another_repository_has_other_checks() {
    let (mut ide, git) = shown(&[]);
    assert!(ide.github_here().is_some());
    ide.refresh_github().unwrap();
    // The answer is on its way when the folder becomes a repository of its own.
    git.now("git rev-parse", MockRun::ok("/w/inner\n/w/inner/.git\n"));
    ide.vcs.root = Some("/w/inner".into());
    ide.github_status_changed(&aide_vcs::Status::default());
    let before = ide.vcs.ui.github.answers;
    ide.vcs.ui.tab = GitTab::Changes;
    ide.tick();
    assert_eq!((ide.github_here().is_none(), ide.vcs.ui.github.answers), (true, before));
}

fn commits(subjects: &[&str]) -> MockRun {
    MockRun::ok(&subjects.iter().map(|subject| format!("{subject}\u{1f}Why: it was wrong.\n\u{1e}\n")).collect::<String>())
}

/// A branch that is not on GitHub yet, with the dialog open.
fn writing(rules: Rules) -> (Ide, Arc<MockProcessHost>) {
    let new = format!("refs/heads/topic\tc1\t\t\t\n{TRUNK}");
    let usual = [
        ("git status", MockRun::ok("## topic\n M a.txt\n")),
        (LIST, MockRun::ok(BRANCHES)),
        ("git for-each-ref", MockRun::ok(&new)),
        ("git log --reverse", commits(&["Fix the login"])),
        ("git push", MockRun::ok("")),
        ("gh pr create", MockRun::ok("https://github.com/me/app/pull/12\n")),
        (ASK, report(&[], "")),
    ];
    let rules: Vec<(&str, MockRun)> = rules.iter().cloned().chain(usual).collect();
    let (mut ide, git) = project(&rules);
    ide.run_command("github.create_pull_request_prompt", Value::Null).unwrap();
    settle(&mut ide);
    (ide, git)
}

fn value(ide: &Ide, key: &str) -> String {
    ide.modals.form.as_ref().map(|form| form.value(key)).unwrap_or_else(|| panic!("no dialog: {}", ide.status))
}

fn fill(ide: &mut Ide, key: &str, value: &str) {
    ide.drive_form(|form| form.set(key, value).map(|()| FormEvent::Changed)).unwrap();
}

/// Presses the button; the error is the one the dialog shows.
fn create(ide: &mut Ide) -> Result<(), String> {
    let done = ide.drive_form(|_| Ok(FormEvent::Button("create")));
    settle(ide);
    done
}

#[test]
fn a_pull_request_starts_from_what_the_commits_say() {
    let (mut ide, git) = writing(&[]);
    assert_eq!(ide.modals.form.as_ref().map(|form| form.kind), Some(FormKind::PullRequest));
    assert_eq!([value(&ide, "title"), value(&ide, "body"), value(&ide, "base")], ["Fix the login", "Why: it was wrong.", "main"]);
    assert_eq!(ide.modals.form.as_ref().unwrap().note, "1 commit of topic to me/app, pushed first; 1 changed file not in a commit yet");
    fill(&mut ide, "body", "It asked twice.\n\nCloses #3");
    create(&mut ide).unwrap();
    assert!(ide.modals.form.is_none());
    assert_eq!(ide.status, "Create Pull Request: https://github.com/me/app/pull/12");
    let runs = git.displayed_runs();
    let place = |command: &str| runs.iter().position(|run| run == command).unwrap_or_else(|| panic!("{command} was not run: {runs:?}"));
    let made = place("gh pr create --title \"Fix the login\" --body-file - --base main");
    assert!(place("git push -u origin topic") < made);
    let input = git.runs.lock().unwrap()[made].input.clone();
    assert_eq!(input.as_deref(), Some("It asked twice.\n\nCloses #3".as_bytes()));
    assert_eq!(ide.github_wait().map(|wait| wait <= 3_000), Some(true), "its checks start now");
}

#[test]
fn another_branch_to_merge_into_has_other_commits() {
    let (mut ide, git) = writing(&[("git log --reverse --format=%s%x1f%b%x1e -n 50 origin/dev..HEAD", commits(&["Add a test", "Fix the login"]))]);
    fill(&mut ide, "title", "Login: ask once");
    fill(&mut ide, "base", "dev");
    settle(&mut ide);
    assert_eq!([value(&ide, "title"), value(&ide, "body")], ["Login: ask once", "- Add a test\n- Fix the login"], "what was typed stays");
    assert!(ide.modals.form.as_ref().unwrap().note.starts_with("2 commits of topic to me/app"));
    // A name that git does not know may be right all the same.
    fill(&mut ide, "base", "next");
    create(&mut ide).unwrap();
    assert!(ran(&git, "gh pr create --title \"Login: ask once\" --body-file - --base next"), "{:?}", git.displayed_runs());
}

#[test]
fn what_was_typed_is_kept_until_the_pull_request_is_there() {
    let (mut ide, git) = writing(&[("gh pr create", MockRun::failing("pull request create failed: the base branch is protected\n", 1))]);
    fill(&mut ide, "title", "Ask once");
    fill(&mut ide, "base", "dev");
    // Closed before git told about the other branch: it stays closed.
    ide.drive_form(|_| Ok(FormEvent::Button("cancel"))).unwrap();
    settle(&mut ide);
    assert!(ide.modals.form.is_none());
    ide.open_pull_prompt().unwrap();
    settle(&mut ide);
    assert_eq!([value(&ide, "title"), value(&ide, "base")], ["Ask once", "dev"]);
    create(&mut ide).unwrap();
    assert_eq!(ide.status, "Create Pull Request failed: pull request create failed: the base branch is protected");
    git.now("gh pr create", MockRun::ok("https://github.com/me/app/pull/12\n"));
    ide.open_pull_prompt().unwrap();
    settle(&mut ide);
    assert_eq!(value(&ide, "title"), "Ask once");
    create(&mut ide).unwrap();
    ide.open_pull_prompt().unwrap();
    settle(&mut ide);
    assert_eq!(value(&ide, "title"), "Fix the login", "the next one starts anew");
}

#[test]
fn a_pull_request_that_cannot_be_made_is_refused() {
    let (mut ide, git) = writing(&[("git log --reverse", MockRun::ok(""))]);
    assert_eq!(create(&mut ide).unwrap_err(), "topic has no commits that main does not have");
    fill(&mut ide, "title", "");
    assert_eq!((create(&mut ide).unwrap_err().as_str(), count(&git, "gh pr create")), ("Give it a title", 0));
    let main = format!("refs/heads/main\tc1\t\torigin\trefs/remotes/origin/main\nrefs/remotes/origin/main\tc1\t\t\t\n{TRUNK}");
    let on_main = [("git status", MockRun::ok("## main...origin/main\n")), (LIST, MockRun::ok(BRANCHES)), ("git for-each-ref", MockRun::ok(&main))];
    let (main, _) = writing(&on_main);
    assert!(main.modals.form.is_none() && main.status.starts_with("pull requests go into main: create a branch"), "{}", main.status);
    let (mut there, _) = shown(&[(ASK, report(&[], PULL))]);
    assert_eq!(painted(&there, "pull"), ["pull-request #12 Topic"]);
    assert_eq!(text(&there)[..3], ["#12 Topic", "topic into main", "review required"]);
    assert_eq!(there.open_pull_prompt().unwrap_err(), "there is a pull request of topic already: #12 Topic");
}

#[test]
fn the_main_branch_of_a_fork_goes_into_the_original() {
    let remotes = "origin\tgit@github.com:me/app.git (fetch)\nupstream\tgit@github.com:team/app.git (fetch)\n";
    let refs = "refs/heads/main\tc1\t\torigin\trefs/remotes/origin/main\nrefs/remotes/origin/main\tc1\t\t\t\n\
                refs/remotes/upstream/HEAD\tc0\trefs/remotes/upstream/main\t\t\n";
    let rules = [
        ("git status", MockRun::ok("## main...origin/main\n")),
        ("git config", MockRun::failing("", 1)),
        ("git remote -v", MockRun::ok(remotes)),
        ("git for-each-ref --format=%(refname) refs/remotes/upstream/", MockRun::ok("refs/remotes/upstream/main\n")),
        ("git for-each-ref", MockRun::ok(refs)),
    ];
    let (mut ide, git) = writing(&rules);
    assert_eq!(ide.modals.form.as_ref().unwrap().note, "1 commit of main to team/app");
    create(&mut ide).unwrap();
    assert!(ran(&git, "gh pr create --title \"Fix the login\" --body-file - --base main") && count(&git, "git push") == 0);
}

#[test]
fn the_template_of_the_repository_is_the_description() {
    let (mut ide, _) = project(&[("git log --reverse", commits(&["Fix the login"]))]);
    ide.services.fs.write("/w/.github/PULL_REQUEST_TEMPLATE.md", b"## What\r\n\r\n## Why\r\n").unwrap();
    ide.open_pull_prompt().unwrap();
    settle(&mut ide);
    assert_eq!([value(&ide, "title"), value(&ide, "body")], ["Fix the login", "## What\n\n## Why"]);
    // In the description Enter starts a new line, and Ctrl+Enter creates.
    let places: Vec<Target> = ide.scene.hits.iter().map(|hit| hit.target.clone()).filter(|target| *target == Target::FormField(1)).collect();
    assert!(!places.is_empty(), "the description is painted");
    click(&mut ide, Target::FormField(1), 1);
    press(&mut ide, Key::Enter);
    ide.dispatch_input(InputEvent::Key(KeyPress { key: Key::Char('x'), modifiers: Modifiers::NONE, text: Some("x".into()) }));
    assert!(ide.modals.form.is_some() && value(&ide, "body").contains("\nx"), "{:?}", value(&ide, "body"));
}

#[test]
fn agents_read_the_checks_and_their_logs() {
    let (mut ide, git) = project(&[]);
    let status = call(&mut ide, "github.status", Value::Null).unwrap();
    assert_eq!((&status["branch"], &status["summary"], &status["checks"][0]["name"]), (&json!("topic"), &json!("1 of 2 checks failed"), &json!("build")));
    let log = call(&mut ide, "github.log", json!({ "lines": 2 })).unwrap();
    assert_eq!(log, json!({ "check": "build", "lines_before": 2, "log": "error[E0308]: mismatched types\n  --> src/lib.rs:2:5" }));
    assert!(call(&mut ide, "github.log", json!({ "check": "deploy" })).unwrap_err().contains("no check called `deploy`"));
    git.now("gh run rerun", MockRun::ok(""));
    call(&mut ide, "github.rerun_failed", Value::Null).unwrap();
    assert!(ran(&git, "gh run rerun --repo github.com/me/app 5 --failed"));
    assert_eq!(ide.status, "Re-run Failed Checks: 1 run started again");
    assert!(ide.github_mark().is_some(), "what is known stays until the next answer");
    git.now(ASK, MockRun::failing("could not connect to api.github.com", 1));
    assert!(call(&mut ide, "github.status", Value::Null).unwrap_err().contains("could not connect"));
}
