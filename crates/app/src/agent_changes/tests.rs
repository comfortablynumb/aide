use super::baseline::{Aside, Baseline, Place};
use crate::git::GitTab;
use crate::ide::Ide;
use crate::services::test_services_with;
use crate::target::Target;
use aide_process::{MockProcessHost, MockRun};
use aide_vcs::FileState;
use aide_workspace::{FileSystem, MemoryFs};
use std::collections::BTreeSet;
use std::sync::Arc;

fn place() -> Place {
    Place { root: "/w".into(), index: "/w/.git/aide-review-index".into(), skipped: BTreeSet::from(["big.bin".to_string()]) }
}

fn git(rules: &[(&str, MockRun)]) -> MockProcessHost {
    let host = rules.iter().fold(MockProcessHost::new().installed("git"), |host, (command, run)| host.on(command, run.clone()));
    host.on("git rev-parse", MockRun::ok("/w\n/w/.git\n")).on("git", MockRun::ok(""))
}

fn changed() -> [(&'static str, MockRun); 3] {
    [
        ("git diff --name-status", MockRun::ok("M\0a.txt\0D\0gone.txt\0")),
        ("git ls-files -z --others", MockRun::ok("new.txt\0big.bin\0")),
        ("git show --no-color :a.txt", MockRun::ok("one\ntwo\nthree\nfour\nfive\nsix\nseven\n")),
    ]
}

fn ran(host: &MockProcessHost, start: &str) -> bool {
    host.displayed_runs().iter().any(|run| run.starts_with(start))
}

/// What was written to the standard input of the last such command.
fn given(host: &MockProcessHost, start: &str) -> String {
    let runs = host.runs.lock().unwrap();
    let run = runs.iter().rev().find(|run| run.display().starts_with(start)).unwrap();
    String::from_utf8(run.input.clone().unwrap()).unwrap()
}

/// An IDE whose agent is about to start in `/w`.
fn ide(rules: &[(&str, MockRun)]) -> (Ide, Arc<MockProcessHost>) {
    let text = "ONE\ntwo\nthree\nfour\nfive\nsix\nSEVEN\n";
    let fs = MemoryFs::new()
        .with_file("/w/a.txt", text)
        .with_file("/w/new.txt", "new\n")
        .with_file("/w/.git/index", "index")
        .with_file("/w/big.bin", &"x".repeat(3 << 20));
    let host = Arc::new(git(rules));
    let mut services = test_services_with(fs, MockProcessHost::new());
    services.processes = host.clone();
    let mut ide = Ide::new(services);
    ide.open_folder("/w").unwrap();
    ide.watch_agent_changes();
    settle(&mut ide);
    (ide, host)
}

fn settle(ide: &mut Ide) {
    (0..4).for_each(|_| ide.drain_agent_changes());
}

fn names(ide: &Ide) -> Vec<(String, FileState)> {
    ide.agent.changes.entries.iter().map(|entry| (entry.path.clone(), entry.unstaged)).collect()
}

#[test]
fn the_files_before_the_agent_are_kept_in_an_index_of_their_own() {
    let fs = MemoryFs::new().with_file("/w/.git/index", "index").with_file("/w/big.bin", &"x".repeat(3 << 20)).with_file("/w/new.txt", "n");
    let host = git(&changed());
    let taken = Baseline { processes: &host, fs: &fs }.take("/w").unwrap();
    assert_eq!(taken, place());
    assert_eq!(fs.read_to_string(&taken.index).unwrap(), "index", "what git knows of the files spares it reading them");
    assert_eq!(given(&host, "git update-index"), "new.txt\0", "a large file is not stored");
    let runs = host.runs.lock().unwrap();
    let writes = runs.iter().filter(|run| ["add", "update-index"].contains(&run.args[0].as_str()));
    assert!(writes.into_iter().all(|run| run.env.contains(&("GIT_INDEX_FILE".into(), taken.index.clone()))), "the next commit is not touched");
}

#[test]
fn changed_deleted_and_new_files_are_listed() {
    let (ide, _) = ide(&changed());
    let expected = [("a.txt", FileState::Modified), ("gone.txt", FileState::Deleted), ("new.txt", FileState::Added)];
    assert_eq!(names(&ide), expected.map(|(path, state)| (path.to_string(), state)));
}

#[test]
fn an_edit_of_the_user_is_not_the_agents() {
    let fs = MemoryFs::new().with_file("/w/a.txt", "AGENT\ntwo\nthree\nfour\nUSER\n");
    let host = git(&[("git show --no-color :a.txt", MockRun::ok("one\ntwo\nthree\nfour\nfive\n")), ("git hash-object", MockRun::ok("abc\n"))]);
    let before = Some("AGENT\ntwo\nthree\nfour\nfive\n".to_string());
    let aside = Aside { edited: [("a.txt".to_string(), before)].into(), ..Aside::default() };
    Baseline { processes: &host, fs: &fs }.changes(&place(), &aside).unwrap();
    assert_eq!(given(&host, "git hash-object"), "one\ntwo\nthree\nfour\nUSER\n");
    assert!(ran(&host, "git update-index --add --cacheinfo 100644,abc,a.txt"));
}

#[test]
fn what_git_and_the_tree_changed_is_not_the_agents() {
    let fs = MemoryFs::new();
    let host = git(&[changed()[0].clone(), changed()[1].clone(), ("git diff --name-only", MockRun::ok("a.txt\0new.txt\0"))]);
    let baseline = Baseline { processes: &host, fs: &fs };
    let left = |aside: &Aside| baseline.changes(&place(), aside).unwrap().into_iter().map(|entry| entry.path).collect::<Vec<_>>();
    assert_eq!(left(&Aside { moved: BTreeSet::from(["new.txt".to_string()]), ..Aside::default() }), ["a.txt", "gone.txt"]);
    let listed = BTreeSet::from(["a.txt".to_string(), "gone.txt".to_string()]);
    assert_eq!(left(&Aside { git: Some(listed), ..Aside::default() }), ["a.txt"], "one is as committed, the other came with git");
    assert_eq!(given(&host, "git update-index --add --remove"), "new.txt\0gone.txt\0");
}

#[test]
fn saving_and_git_commands_are_told_apart_from_the_agents_writes() {
    let (mut ide, _) = ide(&changed());
    ide.open_file("/w/a.txt").unwrap();
    ide.agent_write("/w/a.txt", "agent\n").unwrap();
    assert!(ide.agent.changes.aside.edited.is_empty());
    ide.note_user_edit("/w/a.txt");
    ide.note_user_edit("/elsewhere/a.txt");
    assert_eq!(ide.agent.changes.aside.edited, [("a.txt".to_string(), Some("agent\n".to_string()))].into());
    ide.vcs.root = Some("/w".to_string());
    ide.note_git_command(&["add".to_string()]);
    assert_eq!(ide.agent.changes.aside.git, None, "staging changes no file");
    ide.note_git_command(&["checkout".to_string()]);
    assert_eq!(ide.agent.changes.aside.git.as_ref().map(BTreeSet::len), Some(3));
}

fn show(ide: &mut Ide) {
    ide.show_agent_changes();
    settle(ide);
    ide.select_git_row("file:a.txt");
    ide.sync_git();
    ide.drain_git();
}

#[test]
fn single_changes_are_kept_and_undone() {
    let (mut ide, host) = ide(&changed());
    show(&mut ide);
    assert_eq!((ide.vcs.ui.tab, ide.vcs.ui.diff.changes.len(), ide.git_rows().len()), (GitTab::Agent, 2, 4));
    ide.click_git(&Some(Target::AgentKeepChange(0)), 1);
    assert_eq!(ide.status, "Kept one change of a.txt");
    assert_eq!(given(&host, "git hash-object"), "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\n");
    ide.click_git(&Some(Target::AgentUndoChange(1)), 1);
    assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\n");
    ide.click_git(&Some(Target::AgentUndoChange(0)), 1);
    assert!(ide.status.contains("changed since"), "the diff is of an older text: {}", ide.status);
}

#[test]
fn the_agent_in_front_is_asked_about_its_own_change() {
    let (mut ide, _) = ide(&changed());
    show(&mut ide);
    ide.ask_agent_here().unwrap();
    let rows: Vec<String> = ide.popup.as_ref().unwrap().items.iter().map(|item| item.label.clone()).collect();
    assert_eq!(rows, ["Explain This Change", "Ask Something Else..."], "what it changed is not what Commit takes");
    ide.choose_popup_item();
    ide.tick();
    let question = ide.agent.input.take();
    assert!(question.starts_with("The change since you started:\n\n`a.txt`:\n\n```diff\n@@ line 1 @@\n-one\n+ONE"), "{question}");
}

#[test]
fn whole_files_are_kept_and_undone_after_a_question() {
    let (mut ide, host) = ide(&changed());
    show(&mut ide);
    ide.open_file("/w/new.txt").unwrap();
    ide.prompt_undo_agent_changes(true).unwrap();
    assert!(ide.services.fs.exists("/w/new.txt"), "nothing happens before the answer");
    ide.finish_undo_agent_changes().unwrap();
    assert_eq!(given(&host, "git checkout-index -f -z --stdin"), "gone.txt\0");
    assert_eq!(given(&host, "git -c core.autocrlf=false -c core.eol=lf checkout-index"), "a.txt\0", "it keeps its line ends");
    assert!(!ide.services.fs.exists("/w/new.txt") && ide.editors.find_path("/w/new.txt").is_none());
    settle(&mut ide);
    ide.select_git_row("group:changes");
    assert_eq!(ide.keep_selected_agent_files(), Ok(2), "the new file is gone from the list");
    assert_eq!((given(&host, "git update-index").as_str(), ide.agent.changes.len()), ("a.txt\0gone.txt\0", 0));
}

#[test]
fn unsaved_text_is_not_overwritten() {
    let (mut ide, host) = ide(&changed());
    show(&mut ide);
    ide.open_file("/w/a.txt").unwrap();
    ide.apply_edits_to_tab(0, vec![aide_text::Edit::new(0, 0, "x")]).unwrap();
    assert!(ide.undo_agent_files(&["a.txt".to_string()]).unwrap_err().contains("unsaved"));
    assert!(!ran(&host, "git checkout-index"));
}

#[test]
fn a_new_session_keeps_what_was_not_looked_at() {
    let (mut ide, host) = ide(&changed());
    let takes = |host: &MockProcessHost| host.displayed_runs().iter().filter(|run| *run == "git add -u").count();
    ide.watch_agent_changes();
    assert_eq!(takes(&host), 1);
    ide.keep_all_agent_files().unwrap();
    ide.agent.changes.stale = false;
    ide.watch_agent_changes();
    assert_eq!(takes(&host), 2);
}
