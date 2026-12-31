use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::services::{test_services_with, TestSystem};
use crate::target::Target;
use aide_process::{MockProcessHost, MockRun};
use aide_workspace::MemoryFs;
use std::sync::Arc;

const TREES: &str = "worktree /w\nbranch refs/heads/main\n\nworktree /old\nbranch refs/heads/old\n";

/// A project in the folder `app` of a repository, with an agent chosen
/// that runs in a terminal.
fn ide(rules: &[(&str, MockRun)]) -> (Ide, Arc<MockProcessHost>, Arc<TestSystem>) {
    let host = rules.iter().fold(MockProcessHost::new().installed("git").installed("claude"), |host, (command, run)| host.on(command, run.clone()));
    let host = host
        .on("git rev-parse --show-toplevel", MockRun::ok("/w\n/w/.git\n"))
        .on("git rev-parse --verify", MockRun::failing("", 1))
        .on("git worktree list", MockRun::ok(TREES))
        .on("/usr/bin/claude", MockRun::ok(""))
        .on("git", MockRun::ok(""));
    let host = Arc::new(host);
    let fs = MemoryFs::new().with_file("/w/app/a.txt", "one\n").with_file("/w-worktrees/fix/app/a.txt", "one\n");
    let mut services = test_services_with(fs, MockProcessHost::new());
    let system = Arc::new(TestSystem::default());
    (services.processes, services.system) = (host.clone(), system.clone());
    let mut ide = Ide::new(services);
    ide.open_folder("/w/app").unwrap();
    ide.tick();
    ide.agent.chosen = Some(crate::agents::AgentRun { command: vec!["claude".to_string()], terminal: true });
    (ide, host, system)
}

fn with_worktree(rules: &[(&str, MockRun)]) -> (Ide, Arc<MockProcessHost>, Arc<TestSystem>) {
    let (mut ide, host, system) = ide(rules);
    ide.new_worktree("fix").unwrap();
    ide.tick();
    (ide, host, system)
}

fn ran(host: &MockProcessHost, command: &str) -> bool {
    host.displayed_runs().iter().any(|run| run == command)
}

fn labels(ide: &Ide) -> Vec<(String, bool)> {
    ide.crew().into_iter().map(|member| (member.label, member.in_front)).collect()
}

#[test]
fn an_agent_gets_a_folder_and_a_branch_of_its_own() {
    let (ide, host, _) = with_worktree(&[]);
    assert!(ran(&host, "git worktree add -b fix /w-worktrees/fix"));
    assert_eq!(labels(&ide), [("Project folder".to_string(), false), ("fix".to_string(), true)]);
    assert!(ide.agent.is_running() && ide.agent.page.shown);
    assert_eq!(ide.agent_home().as_deref(), Some("/w-worktrees/fix/app"), "the folder that stands for the project");
    assert!(ide.agent_path("/w-worktrees/fix/app/a.txt").is_ok());
    assert!(ide.agent_path("/w/app/a.txt").unwrap_err().contains("outside"), "it stays out of the project folder");
}

#[test]
fn a_worktree_there_is_already_is_taken() {
    let (mut ide, host, _) = ide(&[]);
    ide.new_worktree("old").unwrap();
    ide.tick();
    assert_eq!(ide.agent.home.as_ref().map(|home| home.folder.as_str()), Some("/old/app"));
    assert!(!host.displayed_runs().iter().any(|run| run.starts_with("git worktree add")));
    ide.switch_agent(0).unwrap();
    ide.new_worktree("old").unwrap();
    ide.tick();
    assert_eq!((ide.crew().len(), ide.agent.number), (2, 1), "its agent comes back");
    ide.new_worktree("main").unwrap();
    ide.tick();
    assert!(ide.status.contains("branch of the project folder"), "{}", ide.status);
    assert!(ide.new_worktree("two words").is_err());
}

#[test]
fn agents_go_on_behind_the_one_in_front() {
    let (mut ide, _, _) = with_worktree(&[]);
    ide.click_agent(&Some(Target::AgentMember(0)));
    assert_eq!((ide.agent.number, ide.agent.page.shown, ide.agent.is_running()), (0, true, false));
    ide.for_each_agent(|ide| {
        if ide.agent.home.is_some() {
            ide.agent_wants_attention();
        }
    });
    let waiting: Vec<bool> = ide.crew().iter().map(|member| member.wants_attention).collect();
    assert_eq!(waiting, [false, true], "the one behind asks for an answer");
    ide.next_agent().unwrap();
    assert_eq!((ide.agent.number, ide.agent.page.wants_attention), (1, false));
    ide.shutdown();
    assert!(ide.agents().all(|agent| !agent.is_running()));
}

#[test]
fn work_is_committed_and_merged() {
    let (mut ide, host, _) = with_worktree(&[("git status --porcelain", MockRun::ok(" M app/a.txt\n"))]);
    ide.prompt_merge_worktree().unwrap();
    assert_eq!(ide.popup.as_ref().map(|popup| popup.mode), Some(PopupMode::MergeWorktree));
    assert!(ide.merge_worktree(Some(" ")).is_err() && ide.merge_worktree(None).is_err());
    ide.merge_worktree(Some("Fix it")).unwrap();
    ide.tick();
    assert!(ran(&host, "git commit -m \"Fix it\"") && ran(&host, "git merge --no-edit fix"));
    let runs = host.runs.lock().unwrap();
    let folder = |command: &str| runs.iter().find(|run| run.display().starts_with(command)).and_then(|run| run.cwd.clone());
    assert_eq!((folder("git commit").as_deref(), folder("git merge").as_deref()), (Some("/w-worktrees/fix"), Some("/w")));
}

#[test]
fn a_worktree_with_changes_is_not_removed() {
    let (mut ide, host, _) = with_worktree(&[("git status --porcelain", MockRun::ok(" M app/a.txt\n"))]);
    assert!(ide.remove_worktree().unwrap_err().contains("not committed"));
    assert!(ide.agent.is_running() && !ran(&host, "git worktree remove /w-worktrees/fix"));
}

#[test]
fn a_removed_worktree_takes_its_agent_and_tabs_along() {
    let (mut ide, host, _) = with_worktree(&[("git status --porcelain", MockRun::ok("")), ("git branch -d", MockRun::failing("not fully merged", 1))]);
    ide.open_file("/w-worktrees/fix/app/a.txt").unwrap();
    ide.open_file("/w/app/a.txt").unwrap();
    ide.remove_worktree().unwrap();
    ide.drain_worktrees();
    assert!(ran(&host, "git worktree remove /w-worktrees/fix") && ide.status.contains("not merged"), "{}", ide.status);
    assert_eq!((labels(&ide), ide.editors.tabs.len()), (vec![("Project folder".to_string(), true)], 1));
    assert!(ide.prompt_remove_worktree().is_err(), "the project folder is no worktree");
}

#[test]
fn closing_keeps_the_folder_and_it_opens_as_a_project() {
    let (mut ide, host, system) = with_worktree(&[]);
    ide.open_worktree().unwrap();
    assert_eq!(*system.opened.lock().unwrap(), ["/w-worktrees/fix/app"]);
    ide.close_worktree().unwrap();
    assert_eq!((ide.crew().len(), ide.agent.number), (1, 0));
    assert!(!host.displayed_runs().iter().any(|run| run.starts_with("git worktree remove")));
    assert!(ide.services.fs.exists("/w-worktrees/fix/app/a.txt"));
}
