//! Questions about what git keeps, with a scripted git.

use super::git::{EXPLAIN_CHANGE, EXPLAIN_COMMIT, REVIEW, REVIEW_COMMIT};
use super::*;
use crate::git::test_support::{ide as project, ran};
use crate::git::GitPane;
use crate::target::Target;
use crate::test_ui::{call, click, press_with};
use aide_process::{MockProcessHost, MockRun};
use aide_ui::{Key, Modifiers, Point};
use serde_json::{json, Value};
use std::sync::Arc;

type Rule<'a> = (&'a str, MockRun);

/// The commands that count and print what is staged.
const COUNT: &str = "git -c core.quotePath=false diff --no-color --no-ext-diff --numstat --cached";
const PRINT: &str = "git -c core.quotePath=false diff --no-color --no-ext-diff --patch --cached";
const TEXT: &str = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\nb\n<<<<<<< HEAD\n=======\nmore\n>>>>>>> topic\n";

/// Runs a command as a tool, which waits for what it reads, and returns
/// the question.
fn asked(ide: &mut Ide, command: &str) -> String {
    call(ide, command, json!({})).unwrap();
    ide.agent.input.take()
}

fn labels(items: &[PopupItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

fn listed(ide: &Ide) -> Vec<&str> {
    labels(&ide.popup.as_ref().unwrap().items)
}

/// Presses the key that asks about what has the keyboard.
fn alt_a(ide: &mut Ide) {
    press_with(ide, Key::Char('a'), Modifiers { alt: true, ..Modifiers::NONE });
}

/// Takes the row of the list with this label.
fn choose(ide: &mut Ide, label: &str) {
    let popup = ide.popup.as_mut().unwrap();
    popup.selected = popup.items.iter().position(|item| item.label == label).unwrap();
    ide.choose_popup_item();
    ide.tick();
}

#[test]
fn the_next_commit_is_reviewed_with_what_is_not_in_it() {
    let rules = [
        ("git status", MockRun::ok("## main\nM  src/a.rs\n M src/b.rs\nUU c.rs\n?? notes.txt\n")),
        (COUNT, MockRun::ok("1\t1\tsrc/a.rs\n")),
        (PRINT, MockRun::ok("diff --git a/src/a.rs b/src/a.rs\n-old\n+new\n")),
    ];
    let (mut ide, _) = project(&rules, &[]);
    ide.vcs.ui.message = "Tidy\n".into();
    ide.run_command("agent.review_my_changes", Value::Null).unwrap();
    assert!(ide.focus == Focus::Panel("agent".into()) && ide.agent.input.is_empty() && ide.status.starts_with("Reading"), "git is read behind the page");
    ide.tick();
    let wanted = "The changes that are staged for the next commit (`git diff --cached`):\n\n\
        ```diff\ndiff --git a/src/a.rs b/src/a.rs\n-old\n+new\n```\n\n\
        Not in it:\n- Still in conflict: `c.rs`\n- Changed, but not staged: `src/b.rs`\n- New, and not followed by git yet: `notes.txt`\n\n\
        The message it is to have:\n\n```\nTidy\n```\n\n";
    assert_eq!(&*ide.agent.input, format!("{wanted}{REVIEW}"));
    assert_eq!((ide.status.as_str(), ide.vcs.ui.reading.under_way), ("", 0));
}

#[test]
fn without_anything_staged_all_changes_are_reviewed() {
    let count = "git -c core.quotePath=false diff --no-color --no-ext-diff --numstat HEAD";
    let (mut ide, git) = project(&[("git status", MockRun::ok("## main\n M a.txt\n")), (count, MockRun::ok("700\t0\ta.txt\n-\t-\tlogo.png\n"))], &[]);
    ide.open_file("/w/a.txt").unwrap();
    ide.edit(aide_editor::EditorAction::Insert("x".into()));
    let question = asked(&mut ide, "agent.review_my_changes");
    let wanted = "All changes since the last commit (`git diff HEAD`):\n\n\
        The diff is too long to show here: `git diff HEAD` prints it. It changes 2 files:\n- `a.txt` (+700 \u{2212}0)\n- `logo.png` (no text)\n\n\
        Not in it:\n- Changed in the editor, but not saved: `a.txt`\n\n";
    assert_eq!(question, format!("{wanted}{REVIEW}"));
    assert!(!git.displayed_runs().iter().any(|run| run.contains("--patch")), "a long diff is not even read");
}

#[test]
fn an_amended_commit_is_reviewed_as_a_whole() {
    let (mut ide, _) = project(
        &[
            ("git status", MockRun::ok("## main\n")),
            (&format!("{COUNT} HEAD^"), MockRun::ok("1\t0\ta.txt\n")),
            (&format!("{PRINT} HEAD^"), MockRun::ok("+one\n")),
        ],
        &[],
    );
    assert_eq!(ide.ask_to_review_changes().unwrap_err(), "there is nothing to commit");
    ide.vcs.ui.amend = Some("First".into());
    assert!(
        asked(&mut ide, "agent.review_my_changes").starts_with("The last commit together with what is staged, as Amend makes it (`git diff --cached HEAD^`):")
    );
}

#[test]
fn a_review_of_nothing_says_so() {
    let (mut ide, _) = project(&[("git status", MockRun::ok("## main\n?? new.txt\n"))], &[]);
    assert_eq!(ide.ask_to_review_changes().unwrap_err(), "there is nothing to commit");
    let (mut ide, _) = project(&[("git status", MockRun::ok("## main\nM  a.txt\n")), (COUNT, MockRun::failing("fatal: bad object", 128))], &[]);
    assert_eq!(call(&mut ide, "agent.review_my_changes", json!({})).unwrap_err(), "fatal: bad object");
    assert!(ide.status.contains("bad object") && ide.agent.input.is_empty() && ide.vcs.ui.reading.under_way == 0);
}

/// Two changed files and a new one, with the Git window in front.
fn changed() -> (Ide, Arc<MockProcessHost>) {
    let rules = [
        ("git status", MockRun::ok("## main\n M src/a.rs\n M src/b.rs\n?? new.txt\n")),
        ("git cat-file", MockRun::ok("14\n")),
        ("git show --no-color HEAD:src/a.rs", MockRun::ok("one\nold\nthree\n")),
        ("git show --no-color HEAD:", MockRun::failing("fatal: path does not exist in 'HEAD'", 128)),
    ];
    let long = "line\n".repeat(650);
    let (mut ide, git) = project(&rules, &[("/w/src/a.rs", "one\ntwo\nthree\n"), ("/w/src/b.rs", &long), ("/w/new.txt", "new\n")]);
    ide.dock.show("git");
    ide.focus_git(GitPane::List);
    ide.select_git_row("file:src/a.rs");
    ide.paint();
    (ide, git)
}

const CHANGE: &str = "`src/a.rs`:\n\n```diff\n@@ line 1 @@\n one\n-old\n+two\n three\n```";

#[test]
fn the_change_of_the_selected_file_is_asked_about() {
    let (mut ide, _) = changed();
    alt_a(&mut ide);
    assert_eq!(listed(&ide), ["Explain This Change", "Ask Something Else...", "Review All Changes before the Commit"]);
    let details: Vec<&str> = ide.popup.as_ref().unwrap().items.iter().map(|item| item.detail.as_str()).collect();
    assert_eq!(details, ["src/a.rs", "src/a.rs", "2 changed files"]);
    choose(&mut ide, "Explain This Change");
    assert_eq!(&*ide.agent.input.take(), format!("The change since the last commit:\n\n{CHANGE}\n\n{EXPLAIN_CHANGE}"));
    // A question that is typed in the list.
    ide.focus_git(GitPane::List);
    alt_a(&mut ide);
    ide.popup.as_mut().unwrap().query = "why two?".into();
    crate::commands::refresh_popup(&mut ide);
    assert_eq!(listed(&ide), ["why two?"]);
    choose(&mut ide, "why two?");
    assert!(ide.agent.input.ends_with("\n\nwhy two?"));
}

#[test]
fn the_changes_of_several_files_are_named_when_they_do_not_fit() {
    let (mut ide, _) = changed();
    let group = ide.git_rows()[0].clone();
    ide.select_git_row(&group.key);
    let question = asked(&mut ide, "agent.ask_about_change");
    let start = format!("The changes of {} files since the last commit:\n\n{CHANGE}\n\n", group.count);
    assert!(question.starts_with(&start), "{question}");
    assert!(question.contains("Changed too, but too long to show here: `src/b.rs`. `git diff HEAD -- FILE` prints"), "{question}");
    ide.vcs.ui.selected = None;
    assert!(ide.ask_about_change("").unwrap_err().starts_with("select a changed file"));
}

/// The Log tab with one commit, whose parents are these.
fn logged(parents: &str, rules: &[Rule]) -> (Ide, Arc<MockProcessHost>) {
    let told = format!("{parents}\nFix it\n\nIt lost lines.\n\n");
    let usual = [
        ("git status", MockRun::ok("## main\n")),
        ("git log", MockRun::ok("abc1234\tAna\t2026-01-02\tFix it\n")),
        ("git show --no-patch --format=%P%n%B abc1234", MockRun::ok(&told)),
    ];
    let rules: Vec<Rule> = rules.iter().cloned().chain(usual).collect();
    let (mut ide, git) = project(&rules, &[]);
    ide.dock.show("git");
    ide.show_git_tab(GitTab::Log);
    ide.paint();
    ide.tick();
    (ide, git)
}

#[test]
fn the_selected_commit_is_explained_and_reviewed() {
    let show = |form: &str| format!("git -c core.quotePath=false show --no-color --no-ext-diff {form} --format= abc1234");
    let (count, print) = (show("--numstat"), show("--patch"));
    let (mut ide, _) = logged("p1", &[(&count, MockRun::ok("1\t0\ta.txt\n")), (&print, MockRun::ok("diff --git a/a.txt b/a.txt\n+one\n"))]);
    alt_a(&mut ide);
    assert_eq!(listed(&ide), ["Explain This Commit", "Review This Commit", "Ask Something Else..."]);
    assert_eq!(ide.popup.as_ref().unwrap().items[0].detail, "abc1234 Fix it");
    choose(&mut ide, "Explain This Commit");
    let about = "The commit `abc1234` of Ana, 2026-01-02:\n\n```\nFix it\n\nIt lost lines.\n```\n\n```diff\ndiff --git a/a.txt b/a.txt\n+one\n```";
    assert_eq!(&*ide.agent.input.take(), format!("{about}\n\n{EXPLAIN_COMMIT}"));
    assert_eq!(asked(&mut ide, "agent.review_commit"), format!("{about}\n\n{REVIEW_COMMIT}"));
}

#[test]
fn a_merge_is_compared_with_the_branch_it_was_made_on() {
    let count = "git -c core.quotePath=false show --no-color --no-ext-diff --numstat --format= -m --first-parent abc1234";
    let (mut ide, _) = logged("p1 p2", &[(count, MockRun::ok("900\t0\ta.txt\n"))]);
    let question = asked(&mut ide, "agent.ask_about_commit");
    assert!(question.starts_with("The merge commit `abc1234`") && question.contains("`git show -m --first-parent abc1234` prints it"), "{question}");
    let (mut empty, _) = logged("p1", &[("git -c", MockRun::ok(""))]);
    assert!(asked(&mut empty, "agent.ask_about_commit").ends_with("It changes no file.\n\n"));
}

/// A merge that stopped at two files, `a.txt` open.
fn in_conflict() -> (Ide, Arc<MockProcessHost>) {
    let rules = [("git status", MockRun::ok("## main\nUU a.txt\nUD gone.txt\nM  b.txt\n"))];
    let (mut ide, git) = project(&rules, &[("/w/a.txt", TEXT), ("/w/.git/MERGE_HEAD", "c2\n")]);
    ide.open_file("/w/a.txt").unwrap();
    ide.vcs_refresh();
    ide.tick();
    ide.paint();
    (ide, git)
}

const VERSIONS: &str = "`git show :1:a.txt` prints the version both sides started from, with `:2:` the current one and with `:3:` the incoming one.";
const SECOND: &str = "In lines 8-11:\n\n```\n<<<<<<< HEAD\n=======\nmore\n>>>>>>> topic\n```";

#[test]
fn the_conflict_at_the_caret_is_asked_about() {
    let (mut ide, _) = in_conflict();
    click(&mut ide, Target::ConflictQuestion(1), 1);
    let question = ide.agent.input.take();
    let wanted = format!(
        "Git stopped while merging.\n\n`a.txt` has 2 merge conflicts between `HEAD` (the current version) and `topic` (the incoming one).\n\n\
        {SECOND}\n\nLeave the other conflict of the file as it is.\n\n{VERSIONS}\n\nResolve it so that"
    );
    assert!(question.starts_with(&wanted), "{question}");
    ide.toggle_agent_page();
    assert_eq!(labels(&ide.quick_fix_items("")), ["Resolve the Merge Conflict with Agent"]);
    ide.ask_agent_here().unwrap();
    assert_eq!(listed(&ide)[..2], ["Resolve the Merge Conflict", "Explain This Code"]);
}

#[test]
fn all_conflicts_of_the_open_file_are_asked_about() {
    let (mut ide, _) = in_conflict();
    ide.caret_to_line(0);
    ide.edit(aide_editor::EditorAction::Insert("x".into()));
    let question = asked(&mut ide, "agent.resolve_conflict");
    assert!(question.contains("`a.txt`, with changes that are not saved yet, has 2 merge conflicts between"), "{question}");
    assert!(question.contains("In lines 2-6:\n\n```\n<<<<<<< HEAD\nours") && question.contains(SECOND), "{question}");
    assert!(question.contains("Resolve them so that") && !question.contains("Leave"), "{question}");
}

#[test]
fn the_files_selected_in_the_window_are_resolved() {
    let (mut ide, _) = in_conflict();
    ide.dock.show("git");
    ide.select_git_row("file:gone.txt");
    alt_a(&mut ide);
    assert_eq!(listed(&ide)[0], "Resolve the Merge Conflict");
    choose(&mut ide, "Resolve the Merge Conflict");
    let question = ide.agent.input.take();
    assert!(question.contains("`gone.txt` is in conflict, but has no marks") && !question.contains("a.txt"), "{question}");
    ide.select_git_row("file:b.txt");
    assert!(ide.selected_in_conflict().is_empty());
    // With a file without conflicts in front, all there are.
    ide.open_file("/w/.git/MERGE_HEAD").unwrap();
    let question = asked(&mut ide, "agent.resolve_conflict");
    assert!(question.contains("`a.txt` has 2 merge conflicts") && question.contains("`gone.txt` is in conflict"), "{question}");
}

#[test]
fn long_conflicts_are_only_named() {
    let long = format!("<<<<<<< HEAD\n{}=======\nx\n>>>>>>> topic\n", "line\n".repeat(300));
    let (mut ide, _) = project(&[("git status", MockRun::ok("## main\nUU a.txt\n"))], &[("/w/a.txt", &long)]);
    let question = asked(&mut ide, "agent.resolve_conflict");
    assert!(question.contains("has 1 merge conflict between") && question.contains("In lines 1-304: too long to show here."), "{question}");
    let (mut without, _) = project(&[("git status", MockRun::ok("## main\n"))], &[]);
    assert_eq!(without.ask_to_resolve().unwrap_err(), "there is no merge conflict here");
}

#[test]
fn the_menus_of_the_window_ask_too() {
    let rows = |ide: &Ide| ide.menu.as_ref().unwrap().items.iter().map(|item| item.label.clone()).collect::<Vec<_>>();
    let (mut ide, git) = in_conflict();
    ide.dock.show("git");
    let index = |ide: &Ide, key: &str| ide.git_rows().iter().position(|row| row.key == key).unwrap();
    let (broken, fine) = (index(&ide, "file:a.txt"), index(&ide, "file:b.txt"));
    ide.open_git_menu(Point::default(), broken);
    assert!(rows(&ide).contains(&"Resolve Conflict with Agent".to_string()) && rows(&ide).contains(&"Ask Agent...".to_string()));
    ide.open_git_menu(Point::default(), fine);
    assert!(!rows(&ide).contains(&"Resolve Conflict with Agent".to_string()));
    let (mut log, _) = logged("p1", &[]);
    log.open_commit_menu(Point::default(), 0);
    assert!(rows(&log).contains(&"Ask Agent...".to_string()));
    assert!(!ran(&git, "git add -- a.txt"), "asking changes nothing");
}
