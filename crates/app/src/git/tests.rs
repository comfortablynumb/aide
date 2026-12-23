use super::{GitPane, GitTab};
use crate::ide::{Focus, Ide};
use crate::popup::PopupMode;
use crate::services::test_services_with;
use crate::target::Target;
use aide_process::{MockProcessHost, MockRun};
use aide_ui::{Key, KeyPress, Modifiers};
use aide_workspace::MemoryFs;
use std::sync::Arc;

const STATUS: &str = "## main\n M src/a.rs\nA  b.rs\n?? notes/new.txt\n";

fn ide() -> (Ide, Arc<MockProcessHost>) {
    let fs = MemoryFs::new().with_file("/w/src/a.rs", "one\ntwo\nthree\n").with_file("/w/b.rs", "new\n").with_file("/w/notes/new.txt", "\0\0");
    let git = MockProcessHost::new()
        .installed("git")
        .on("git rev-parse", MockRun::ok("/w\n"))
        .on("git status", MockRun::ok(STATUS))
        .on("git diff", MockRun::ok(""))
        .on("git cat-file -s HEAD:src/a.rs", MockRun::ok("12\n"))
        .on("git cat-file", MockRun::failing("fatal: path does not exist in 'HEAD'", 128))
        .on("git show --no-color HEAD:src/a.rs", MockRun::ok("one\nold\nthree\n"))
        .on("git show --no-color HEAD:", MockRun::failing("fatal: path does not exist in 'HEAD'", 128))
        .on("git show --no-color --stat", MockRun::ok("commit abc1234\n\n    First\n\n+added\n"))
        .on("git log", MockRun::ok("abc1234\tAna\t2026-01-02\tFirst\ndef5678\tBo\t2026-01-01\tStart\n"))
        .on("git add", MockRun::ok(""))
        .on("git reset", MockRun::ok(""))
        .on("git checkout", MockRun::ok(""))
        .on("git commit", MockRun::ok("[main abc1234] Trim\n"));
    let git = Arc::new(git);
    let mut services = test_services_with(fs, MockProcessHost::new());
    services.processes = git.clone();
    let mut ide = Ide::new(services);
    ide.open_folder("/w").unwrap();
    ide.dock.show("git");
    ide.vcs_refresh();
    ide.tick();
    (ide, git)
}

fn press(key: Key, text: Option<&str>) -> KeyPress {
    KeyPress { key, modifiers: Modifiers::NONE, text: text.map(str::to_string) }
}

fn labels(ide: &Ide) -> Vec<String> {
    ide.git_rows().iter().map(|row| format!("{}{}", "  ".repeat(row.depth), row.label)).collect()
}

fn ran(git: &MockProcessHost, command: &str) -> bool {
    git.displayed_runs().iter().any(|run| run == command)
}

fn diff_marks(ide: &Ide) -> Vec<String> {
    let number = |line: Option<usize>| line.map_or("-".to_string(), |line| line.to_string());
    ide.vcs.ui.diff.rows.iter().map(|row| format!("{} {} {}", number(row.old_line), number(row.new_line), row.text)).collect()
}

#[test]
fn the_changes_are_a_tree_and_the_first_file_shows_its_diff() {
    let (mut ide, _) = ide();
    assert_eq!(labels(&ide), ["Changes", "  src", "    a.rs", "  b.rs", "Unversioned Files", "  notes", "    new.txt"]);
    assert_eq!(ide.vcs.ui.selected.as_deref(), Some("file:src/a.rs"));
    assert_eq!(ide.vcs.ui.diff.path.as_deref(), Some("src/a.rs"));
    assert_eq!(diff_marks(&ide), ["- - @@ line 1 @@", "1 1 one", "2 - old", "- 2 two", "3 3 three"]);
    assert_eq!((ide.vcs.ui.diff.added, ide.vcs.ui.diff.removed), (1, 1));

    ide.paint();
    let hit = |ide: &Ide, target: Target| ide.scene.hits.iter().any(|hit| hit.target == target);
    assert!(hit(&ide, Target::GitRow(2)) && hit(&ide, Target::GitCheck(2)) && hit(&ide, Target::GitArrow(1)));
    assert!(hit(&ide, Target::GitMessage) && hit(&ide, Target::GitSplitter) && hit(&ide, Target::GitTab(GitTab::Log)));
    assert!(hit(&ide, Target::Command("vcs.commit_typed".into())) && hit(&ide, Target::Command("vcs.next_change".into())));
}

#[test]
fn a_new_file_is_all_added_and_a_binary_one_says_so() {
    let (mut ide, _) = ide();
    ide.select_git_row("file:b.rs");
    ide.tick();
    assert_eq!(diff_marks(&ide), ["- - @@ line 1 @@", "- 1 new"]);
    ide.select_git_row("file:notes/new.txt");
    ide.tick();
    assert_eq!(ide.vcs.ui.diff.note.as_deref(), Some("Binary file"));
    assert!(ide.vcs.ui.diff.rows.is_empty());
    ide.select_git_row("group:changes");
    ide.tick();
    assert_eq!(ide.vcs.ui.diff, super::FileDiff::default(), "a folder has no diff");
}

#[test]
fn the_whole_file_can_be_shown_and_changes_stepped_through() {
    let (mut ide, _) = ide();
    ide.vcs.ui.whole_file = true;
    ide.vcs.ui.stale = true;
    ide.tick();
    assert_eq!(diff_marks(&ide), ["1 1 one", "2 - old", "- 2 two", "3 3 three"]);
    ide.git_next_change(true);
    assert_eq!(ide.vcs.ui.content_scroll, 0, "the only change is on screen already");
    ide.vcs.ui.content_scroll = 3;
    ide.git_next_change(false);
    assert_eq!(ide.vcs.ui.content_scroll, 0);
}

#[test]
fn a_checkbox_stages_what_its_row_stands_for_and_unstages_what_is_staged() {
    let (mut ide, git) = ide();
    assert!(ide.click_git(&Some(Target::GitCheck(2)), 1));
    assert!(ran(&git, "git add -- /w/src/a.rs"));
    ide.click_git(&Some(Target::GitCheck(3)), 1);
    assert!(ran(&git, "git reset -q HEAD -- /w/b.rs"), "b.rs was staged");
    ide.click_git(&Some(Target::GitCheck(0)), 1);
    assert!(ran(&git, "git add -- /w/src/a.rs /w/b.rs"), "the group stands for both files: {:?}", git.displayed_runs());
}

#[test]
fn keys_walk_the_tree_close_folders_and_stage() {
    let (mut ide, git) = ide();
    ide.focus_git(GitPane::List);
    assert!(ide.git_key(&press(Key::Down, None)));
    assert_eq!(ide.vcs.ui.selected.as_deref(), Some("file:b.rs"));
    ide.git_key(&press(Key::Up, None));
    ide.git_key(&press(Key::Left, None));
    assert_eq!(ide.vcs.ui.selected.as_deref(), Some("dir:changes:src/"), "Left on a file goes to its folder");
    ide.git_key(&press(Key::Left, None));
    assert_eq!(labels(&ide)[..3], ["Changes", "  src", "  b.rs"]);
    ide.git_key(&press(Key::Right, None));
    ide.git_key(&press(Key::Space, Some(" ")));
    assert!(ran(&git, "git add -- /w/src/a.rs"), "Space stages the folder");
    ide.git_key(&press(Key::Tab, None));
    assert_eq!(ide.vcs.ui.pane, GitPane::Content);
    assert!(!ide.git_key(&press(Key::F(5), None)), "other keys go on to the keymap");
    ide.focus = Focus::Editor;
    assert!(!ide.git_key(&press(Key::Down, None)));
}

#[test]
fn a_double_click_opens_the_file_and_closes_a_folder() {
    let (mut ide, _) = ide();
    ide.click_git(&Some(Target::GitRow(1)), 2);
    assert_eq!(labels(&ide)[..3], ["Changes", "  src", "  b.rs"]);
    ide.click_git(&Some(Target::GitArrow(1)), 1);
    ide.click_git(&Some(Target::GitRow(2)), 2);
    assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/src/a.rs"));
    assert_eq!(ide.focus, Focus::Editor);
}

#[test]
fn the_message_is_typed_in_the_window_and_enter_commits() {
    let (mut ide, git) = ide();
    assert_eq!(ide.commit_typed().unwrap_err(), "Type a commit message first");
    assert!(ide.vcs.ui.typing, "the field takes the keys");

    for text in ["T", "r", "i", "m", "x"] {
        ide.git_key(&press(Key::Char(text.chars().next().unwrap()), Some(text)));
    }

    ide.git_key(&press(Key::Backspace, None));
    assert_eq!(ide.vcs.ui.message, "Trim");
    ide.git_key(&press(Key::Enter, None));
    assert!(ran(&git, "git commit -m Trim"), "something is staged, so only that is committed: {:?}", git.displayed_runs());
    assert_eq!((ide.vcs.ui.message.as_str(), ide.vcs.ui.typing), ("", false));
    assert_eq!(ide.status, "[main abc1234] Trim");
}

#[test]
fn rolling_back_asks_first_and_leaves_unversioned_files_alone() {
    let (mut ide, git) = ide();
    ide.select_git_row("file:notes/new.txt");
    assert!(ide.prompt_rollback().unwrap_err().starts_with("Unversioned files"));
    ide.select_git_row("group:changes");
    ide.prompt_rollback().unwrap();
    assert_eq!(ide.popup.as_ref().map(|popup| popup.mode), Some(PopupMode::Rollback));
    assert!(!ran(&git, "git checkout HEAD -- /w/src/a.rs"), "nothing happens before Enter");
    ide.finish_rollback().unwrap();
    assert!(ran(&git, "git reset -q HEAD -- /w/b.rs"), "a new file only leaves the next commit");
    assert!(ran(&git, "git checkout HEAD -- /w/src/a.rs"));
    assert_eq!(ide.status, "Rolled back 2 files");
}

#[test]
fn the_log_lists_commits_and_shows_the_selected_one() {
    let (mut ide, git) = ide();
    ide.show_git_tab(GitTab::Log);
    assert!(!ide.vcs.ui.log.read, "git is still asked");
    ide.tick();
    let log = &ide.vcs.ui.log;
    assert!(log.read);
    assert_eq!(log.commits.iter().map(|commit| commit.subject.as_str()).collect::<Vec<_>>(), ["First", "Start"]);
    assert_eq!(log.lines[0].text, "commit abc1234");
    ide.git_key(&press(Key::Down, None));
    ide.tick();
    assert_eq!(ide.vcs.ui.log.selected, 1);
    assert!(git.displayed_runs().iter().any(|run| run.ends_with("--format=fuller def5678")));
    ide.paint();
    assert!(ide.scene.hits.iter().any(|hit| hit.target == Target::GitCommitRow(1)));
}

#[test]
fn nothing_is_read_while_the_window_is_hidden() {
    let (mut ide, git) = ide();
    ide.dock.hide("git");
    let before = git.displayed_runs().len();
    ide.select_git_row("file:b.rs");
    ide.tick();
    assert_eq!(git.displayed_runs().len(), before);
    assert_eq!(ide.vcs.ui.diff.path.as_deref(), Some("src/a.rs"));
}

fn menu_labels(ide: &mut Ide, key: &str) -> Vec<String> {
    let index = ide.git_rows().iter().position(|row| row.key == key).unwrap();
    ide.open_git_menu(aide_ui::Point::new(5.0, 5.0), index);
    ide.menu.as_ref().unwrap().items.iter().map(|item| item.label.clone()).collect()
}

#[test]
fn unversioned_files_and_folders_are_added_to_gitignore_from_the_menu() {
    let (mut ide, _) = ide();
    let offered = "Add to .gitignore".to_string();
    assert!(!menu_labels(&mut ide, "file:src/a.rs").contains(&offered) && !menu_labels(&mut ide, "group:unversioned").contains(&offered));
    let row = menu_labels(&mut ide, "dir:unversioned:notes/").iter().position(|label| *label == offered).unwrap();
    ide.click_menu(Some(Target::MenuRow(row)));
    let ignored = |ide: &Ide| ide.services.fs.read_to_string("/w/.gitignore").unwrap();
    assert_eq!(ignored(&ide), "/notes/\n");
    let index = &ide.workspace.as_ref().unwrap().index;
    assert!(index.contains("/w/.gitignore") && !index.contains("/w/notes/new.txt"));

    // Through its tab when it is open; the same line only once.
    ide.open_file("/w/.gitignore").unwrap();
    ide.ignore_path("notes/new.txt").unwrap();
    ide.ignore_path("notes/").unwrap();
    assert_eq!(ignored(&ide), "/notes/\n/notes/new.txt\n");
    assert_eq!(ide.editors.active_document().unwrap().buffer().text(), ignored(&ide));
    assert!(ide.ignore_path("src/a.rs").unwrap_err().contains("not unversioned"));
}
