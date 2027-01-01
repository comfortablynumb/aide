//! Context menus: a short list of commands opened with the right mouse
//! button at the place it was pressed.

use crate::ide::{Focus, Ide};
use crate::target::Target;
use crate::term_session::TermPlace;
use aide_ui::{Key, KeyPress, Point};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub action: MenuAction,
    /// Starts a new group: a line is drawn above the row.
    pub separated: bool,
    /// Drawn with a tick: the one of several that is in use.
    pub checked: bool,
}

/// What a row of a menu does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    /// Runs a command; it acts on what the menu was opened for.
    Command(&'static str),
    /// Makes a run configuration the one the toolbar runs.
    SelectConfig(String),
    /// Builds C and C++ projects in another way.
    BuildVariant(aide_runner::Variant),
    /// Colours SQL files as a dialect.
    SqlDialect(aide_syntax::SqlDialect),
    /// Stores the active file in another way.
    Encoding(aide_workspace::Encoding),
    LineEnding(aide_text::LineEnding),
    /// Indents the active file in another way.
    Indentation(aide_workspace::Indent),
    /// Nothing: the row is the title of the rows under it.
    Heading,
    /// Lists every run configuration of a language in the menu.
    MoreConfigs(&'static str),
}

impl MenuItem {
    /// The command of the row, whose shortcut is shown beside it.
    pub fn command(&self) -> Option<&'static str> {
        match &self.action {
            MenuAction::Command(command) => Some(command),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextMenu {
    pub origin: Point,
    pub items: Vec<MenuItem>,
    /// Row chosen with the keyboard.
    pub selected: Option<usize>,
}

/// Rows of the Project tree's menu: label, command, starts a group.
const TREE_MENU: [(&str, &str, bool); 14] = [
    ("New File...", "project.new_file", false),
    ("New Folder...", "project.new_folder", false),
    ("Find in Folder...", "project.find_in_folder", true),
    ("Copy", "project.copy", true),
    ("Paste", "project.paste", false),
    ("Copy Path", "project.copy_path", false),
    ("Copy Relative Path", "project.copy_relative_path", false),
    ("Compare With...", "project.compare", true),
    ("Local History...", "project.local_history", false),
    ("Rename...", "project.rename", true),
    ("Delete...", "project.delete", false),
    ("Open in Terminal", "project.open_in_terminal", true),
    (crate::reveal::TITLE, "project.show_in_folder", false),
    ("Reload from Disk", "workspace.reload", false),
];

/// What a project with C files has in that menu, too.
const NEW_PAIR: &str = "c.new_pair_prompt";

/// Rows of an editor tab's menu; the commands act on the active tab.
const TAB_MENU: [(&str, &str, bool); 15] = [
    ("Close", "file.close", false),
    ("Close Other Tabs", "file.close_others", false),
    ("Close All Tabs", "file.close_all", false),
    ("Close Tabs to the Left", "file.close_left", false),
    ("Close Tabs to the Right", "file.close_right", false),
    ("Close Unmodified Tabs", "file.close_unmodified", false),
    ("Pin or Unpin Tab", "window.toggle_pin", true),
    ("Copy Path", "file.copy_path", true),
    ("Save", "file.save", false),
    ("Compare With...", "compare.ask", true),
    ("Compare With Saved", "compare.with_saved", false),
    ("Local History...", "history.show", false),
    ("Split Right", "window.split_right", true),
    ("Select in Project Tree", "window.show_project", false),
    (crate::reveal::TITLE, "file.show_in_folder", false),
];

/// Rows of the menu of a variable, of a watch and of a frame in the
/// Debug tool window; the commands act on the selected line.
/// What the right button offers on a line number; the commands act on
/// the line of the caret, which is put there.
const BREAKPOINT_MENU: [(&str, &str, bool); 5] = [
    ("Set or Remove Breakpoint", "debug.toggle_breakpoint", false),
    ("Stop on a Condition...", "debug.edit_breakpoint", true),
    ("Stop after a Number of Hits...", "debug.edit_breakpoint_hits", false),
    ("Log a Message Instead...", "debug.edit_breakpoint_log", false),
    ("View Breakpoints...", "debug.view_breakpoints", true),
];
const VARIABLE_MENU: [(&str, &str, bool); 7] = [
    ("Set Value...", "debug.set_value", false),
    ("Copy Value", "debug.copy_value", true),
    ("Copy Name", "debug.copy_name", false),
    ("Add to Watches", "debug.watch_selected", true),
    ("Break When It Changes", "debug.break_on_change", false),
    ("Show in Memory", "debug.show_memory", false),
    ("Evaluate Expression...", "debug.evaluate_expression", false),
];
const WATCH_MENU: [(&str, &str, bool); 6] = [
    ("Copy Value", "debug.copy_value", false),
    ("Copy Name", "debug.copy_name", false),
    ("Break When It Changes", "debug.break_on_change", true),
    ("Show in Memory", "debug.show_memory", false),
    ("Remove Watch", "debug.remove_selected_watch", true),
    ("Evaluate Expression...", "debug.evaluate_expression", false),
];
/// Only offered for what git does not know.
const RESOLVE: &str = "agent.resolve_conflict";
const IGNORE: &str = "vcs.ignore_selected";
/// What the right button offers on a row of the Git tool window's tree;
/// the commands act on the selected row.
const CHANGE_MENU: [(&str, &str, bool); 9] = [
    ("Jump to Source", "vcs.open_change", false),
    ("Resolve Conflict with Agent", RESOLVE, false),
    ("Stage or Unstage", "vcs.toggle_staged", true),
    ("Add to .gitignore", IGNORE, false),
    ("Rollback...", "vcs.rollback_prompt", false),
    ("Show History", "vcs.show_history", true),
    ("Annotate", "vcs.annotate", false),
    ("Ask Agent...", "agent.ask", true),
    ("Refresh", "vcs.refresh", true),
];

/// The same for the files the agent changed.
const AGENT_CHANGE_MENU: [(&str, &str, bool); 5] = [
    ("Jump to Source", "vcs.open_change", false),
    ("Keep", "agent.keep_changes", true),
    ("Undo...", "agent.undo_changes_prompt", false),
    ("Ask Agent...", "agent.ask", true),
    ("Refresh", "agent.refresh_changes", true),
];

/// What can be done with the worktree of an agent.
const WORKTREE_MENU: [(&str, &str, bool); 5] = [
    ("Review Changes", "agent.review_changes", false),
    ("Merge into the Project's Branch...", "agent.merge_worktree_prompt", false),
    ("Open in New Window", "agent.open_worktree", true),
    ("Close, Keep the Folder", "agent.close_worktree", false),
    ("Remove Worktree...", "agent.remove_worktree_prompt", false),
];

/// What the right button offers on a commit, and on one of the plan of an
/// interactive rebase.
const COMMIT_MENU: [(&str, &str, bool); 8] = [
    ("Cherry-Pick", "vcs.cherry_pick", false),
    ("Revert Commit", "vcs.revert", false),
    ("New Branch from Here...", "vcs.branch_from_commit", true),
    ("New Tag Here...", "vcs.new_tag", false),
    ("Interactive Rebase from Here...", "vcs.rebase_plan", false),
    ("Ask Agent...", "agent.ask", true),
    ("Copy Hash", "vcs.copy_hash", true),
    ("Refresh", "vcs.refresh", false),
];
const PLAN_MENU: [(&str, &str, bool); 7] = [
    ("Pick (P)", "vcs.rebase_pick", false),
    ("Reword... (R)", "vcs.rebase_reword", false),
    ("Squash into the One Above (S)", "vcs.rebase_squash", false),
    ("Fixup: Squash without Its Message (F)", "vcs.rebase_fixup", false),
    ("Drop (D)", "vcs.rebase_drop", false),
    ("Move Up (Alt+Up)", "vcs.rebase_up", true),
    ("Move Down (Alt+Down)", "vcs.rebase_down", false),
];

/// What the mark of a changed line offers; the commands act on the change
/// at the caret, which is put there.
const MARK_MENU: [(&str, &str, bool); 6] = [
    ("Roll Back Change", "vcs.rollback_change", true),
    ("Stage Change", "vcs.stage_change", false),
    ("Unstage Change", "vcs.unstage_change", false),
    ("Next Change", "nav.next_change", true),
    ("Previous Change", "nav.previous_change", false),
    ("Compare With Saved", "compare.with_saved", true),
];

/// What the right button offers over the text of the editor.
const EDITOR_MENU: [(&str, &str, bool); 22] = [
    ("Cut", "editor.cut", false),
    ("Copy", "editor.copy", false),
    ("Paste", "editor.paste", false),
    ("Paste from History...", "editor.paste_from_history", false),
    ("Select All", "editor.select_all", false),
    ("Go to Declaration or Usages", "nav.go_to_definition", true),
    ("Go to Implementation", "nav.go_to_implementation", false),
    ("Go to Type Definition", "nav.go_to_type_definition", false),
    ("Header or Source", "c.switch_header_source", false),
    ("Find Usages", "nav.find_usages", false),
    ("Call Hierarchy", "nav.show_callers", false),
    ("Type Hierarchy", "nav.show_subtypes", false),
    ("Quick Documentation", "editor.quick_documentation", false),
    ("Rename...", "refactor.rename_symbol", true),
    ("Quick Fixes", "editor.show_quick_fixes", false),
    ("Reformat Code", "editor.reformat", false),
    ("Organize Imports", "refactor.organize_imports", false),
    ("Comment with Line Comment", "editor.toggle_line_comment", false),
    ("Surround With...", "editor.surround_with", false),
    ("Ask Agent...", "agent.ask", true),
    ("Run to Cursor", "debug.run_to_cursor", true),
    ("Select in Project Tree", "window.show_project", false),
];
/// Over the rows of a tool window, and over the agent's terminal.
const PANEL_MENU: [(&str, &str, bool); 3] =
    [("Copy", "panel.copy", false), ("Select All", "panel.select_all", false), ("Jump to Source", "panel.activate", true)];
/// What the right button offers on a test, or on what several are in.
const TEST_MENU: [(&str, &str, bool); 6] = [
    ("Run Again", "test.run_selected", false),
    ("Run Failed Tests", "run.failed_tests", false),
    ("Go to Test", "test.open_selected", true),
    ("Go to Failure", "test.open_failure", false),
    ("Copy Name", "test.copy_name", true),
    ("Show Failed Only", "test.toggle_failed_only", false),
];
/// What the right button offers in the GitHub tab.
const GITHUB_MENU: [(&str, &str, bool); 3] =
    [("Open on GitHub", "github.open", false), ("Re-run Failed Checks", "github.rerun_failed", false), ("Refresh", "github.refresh", false)];
const MARKDOWN_MENU: [(&str, &str, bool); 3] =
    [("Copy", "markdown.copy", false), ("Select All", "markdown.select_all", false), ("Show Source", "markdown.toggle_preview", true)];
const TERMINAL_MENU: [(&str, &str, bool); 2] = [("Copy", "agent.copy_selection", false), ("Paste", "agent.paste", false)];
const PROGRAM_MENU: [(&str, &str, bool); 2] = [("Copy", "run.copy_selection", false), ("Paste", "run.paste", false)];
const DEBUGGED_MENU: [(&str, &str, bool); 2] = [("Copy", "debug.copy_selection", false), ("Paste", "debug.paste", false)];
const SHELL_MENU: [(&str, &str, bool); 4] = [
    ("Copy", "terminal.copy_selection", false),
    ("Paste", "terminal.paste", false),
    ("New Terminal Tab", "terminal.new_tab", true),
    ("Close Terminal Tab", "terminal.close_tab", false),
];

const FRAME_MENU: [(&str, &str, bool); 2] = [("Copy Stack", "debug.copy_stack", false), ("Ask Agent Why It Stopped", "agent.ask_about_stop", true)];

impl ContextMenu {
    fn new(origin: Point, rows: &[(&'static str, &'static str, bool)]) -> Self {
        let item = |&(label, command, separated): &(&'static str, &'static str, bool)| MenuItem {
            label: label.to_string(),
            action: MenuAction::Command(command),
            separated,
            checked: false,
        };
        let items = rows.iter().map(item).collect();
        Self { origin, items, selected: None }
    }

    pub fn for_tree(origin: Point) -> Self {
        Self::new(origin, &TREE_MENU)
    }

    pub fn for_tab(origin: Point) -> Self {
        Self::new(origin, &TAB_MENU)
    }

    fn move_selection(&mut self, delta: isize) {
        let count = self.items.len() as isize;
        let mut next = match self.selected {
            Some(current) => (current as isize + delta).rem_euclid(count),
            None if delta > 0 => 0,
            None => count - 1,
        };

        // Titles are passed over.
        for _ in 0..count {
            if self.items[next as usize].action != MenuAction::Heading {
                break;
            }

            next = (next + delta.signum()).rem_euclid(count);
        }

        self.selected = Some(next as usize);
    }
}

impl Ide {
    /// Opens the Project tree's menu for a row, or for the project folder
    /// when the click was below the rows.
    pub(crate) fn open_tree_menu(&mut self, origin: Point, path: Option<String>) {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone());

        let Some(path) = path.or(root) else {
            return self.set_status("Open a folder first");
        };

        self.tree.selected = Some(path);
        self.focus = Focus::Tree;
        let mut menu = ContextMenu::for_tree(origin);

        if self.workspace.as_ref().is_some_and(|workspace| workspace.index.files().any(crate::fileops::is_c_file)) {
            let action = MenuAction::Command(NEW_PAIR);
            menu.items.insert(1, MenuItem { label: "New C Header and Source...".into(), action, separated: false, checked: false });
        }

        self.menu = Some(menu);
        self.request_redraw();
    }

    /// Opens the menu of a line of the Debug tool window's tree, which
    /// becomes the selected one, or of the frames (`line` is `None`).
    pub(crate) fn open_debug_menu(&mut self, origin: Point, line: Option<usize>) {
        if let Some(line) = line {
            self.click_debug_tree(line, false);
        }

        let watch = self.selected_tree_line().is_some_and(|line| line.kind == crate::debug::TreeKind::Watches);
        let rows: &[(&'static str, &'static str, bool)] = match (line, watch) {
            (None, _) => &FRAME_MENU,
            (Some(_), true) => &WATCH_MENU,
            (Some(_), false) => &VARIABLE_MENU,
        };
        self.menu = Some(ContextMenu::new(origin, rows));
        self.request_redraw();
    }

    /// Opens the menu of the editor's text. The caret goes to the mouse,
    /// unless that is on the selected text.
    pub(crate) fn open_editor_menu(&mut self, origin: Point) {
        self.focus = Focus::Editor;
        let selected = self.editors.active_view().map(|view| view.selections.primary().start()..view.selections.primary().end());

        if let Some(offset) = self.editor_offset_at(origin).filter(|offset| !selected.is_some_and(|selected| selected.contains(offset))) {
            self.edit(aide_editor::EditorAction::SetCursor { offset, extend: false });
        }

        self.open_menu(origin, &EDITOR_MENU);
    }

    /// Opens the menu of a list-like tool window; the row under the mouse
    /// is selected unless it is among the selected ones.
    pub(crate) fn open_panel_menu(&mut self, origin: Point, (window, row): (String, Option<usize>)) {
        self.focus = Focus::Panel(window.clone());

        if window == "git" {
            self.focus_git(crate::git::GitPane::Content);
        }

        let question = self.window_question(&window);
        let paste = (window == "run" && self.run.console.session.is_some()).then_some(("Paste", "run.paste", false));
        let state = self.panels.entry(window).or_default();

        if let Some(row) = row.filter(|row| !state.selection().is_some_and(|rows| rows.contains(row))) {
            (state.selected, state.anchor) = (Some(row), None);
        }

        let question = question.map(|(label, command)| (label, command, true));
        self.open_menu(origin, &PANEL_MENU.into_iter().chain(paste).chain(question).collect::<Vec<_>>());
    }

    /// The menu of a row of the list of tests, which is selected.
    pub(crate) fn open_test_menu(&mut self, origin: Point, index: usize) {
        self.focus_tests();
        self.select_test_row(index);
        let test = self.selected_test();
        let fails = test.is_some_and(|at| self.failure_place(at).is_some());
        let fits = |command: &str| match command {
            "test.open_selected" => test.is_some(),
            "test.open_failure" => fails,
            "run.failed_tests" => self.run.failed_tests() > 0,
            _ => true,
        };
        let rows: Vec<_> = TEST_MENU.iter().filter(|(_, command, _)| fits(command)).copied().collect();
        self.open_menu(origin, &rows);
    }

    /// Opens the menu of a line number (`line` is 1-based); the caret goes
    /// to that line.
    pub(crate) fn open_breakpoint_menu(&mut self, origin: Point, line: usize) {
        self.caret_to_line(line - 1);
        self.focus = Focus::Editor;
        self.open_menu(origin, &BREAKPOINT_MENU);
    }

    /// The menu of the editor's text, opened with the keyboard.
    pub(crate) fn open_menu_at_caret(&mut self) {
        let text = self.geometry.editor_text;
        let origin = self.scene.caret.map_or(Point::new(text.x + 40.0, text.y + 40.0), |caret| Point::new(caret.x, caret.bottom()));
        self.open_menu(origin, &EDITOR_MENU);
    }

    pub(crate) fn open_mark_menu(&mut self, origin: Point) {
        self.open_menu(origin, &MARK_MENU);
    }

    /// The menu of the rendered view, whose selection stays.
    pub(crate) fn open_markdown_menu(&mut self, origin: Point) {
        self.focus = Focus::Editor;
        let alone = self.markdown_previewed().is_some();
        self.open_menu(origin, if alone { &MARKDOWN_MENU } else { &MARKDOWN_MENU[..2] });
    }

    pub(crate) fn open_terminal_menu(&mut self, origin: Point, place: TermPlace) {
        self.focus = Focus::Panel(place.window().to_string());
        let menu: &[_] = match place {
            TermPlace::Agent => &TERMINAL_MENU,
            TermPlace::Shell => &SHELL_MENU,
            TermPlace::Run => &PROGRAM_MENU,
            TermPlace::Debug => &DEBUGGED_MENU,
        };
        self.open_menu(origin, menu);
    }

    fn open_menu(&mut self, origin: Point, rows: &[(&'static str, &'static str, bool)]) {
        self.menu = Some(ContextMenu::new(origin, rows));
        self.request_redraw();
    }

    /// Opens the menu of a row of the Git tool window's tree, which
    /// becomes the selected one.
    pub(crate) fn open_git_menu(&mut self, origin: Point, index: usize) {
        if let Some(row) = self.git_rows().get(index) {
            self.select_git_row(&row.key);

            if self.vcs.ui.tab == crate::git::GitTab::Agent {
                return self.open_menu(origin, &AGENT_CHANGE_MENU);
            }

            let (ignorable, conflicts) = (crate::git::unversioned_path(row).is_some(), !self.selected_in_conflict().is_empty());
            let fits = |command: &str| (ignorable || command != IGNORE) && (conflicts || command != RESOLVE);
            let rows: Vec<_> = CHANGE_MENU.iter().filter(|(_, command, _)| fits(command)).copied().collect();
            self.menu = Some(ContextMenu::new(origin, &rows));
            self.request_redraw();
        }
    }

    /// Opens the menu of the worktree of the agent in front.
    pub(crate) fn open_worktree_menu(&mut self, origin: Point) {
        self.open_menu(origin, &WORKTREE_MENU);
    }

    /// Opens the menu of a row of the GitHub tab, which becomes the
    /// selected one.
    pub(crate) fn open_github_menu(&mut self, origin: Point, index: usize) {
        self.select_github_row(index);
        let question = self.window_question("git").map(|(label, command)| (label, command, true));
        self.open_menu(origin, &GITHUB_MENU.into_iter().chain(question).collect::<Vec<_>>());
    }

    /// Opens the menu of a commit, which becomes the selected one.
    pub(crate) fn open_commit_menu(&mut self, origin: Point, index: usize) {
        self.select_git_commit(index);
        self.open_menu(origin, if self.vcs.ui.planning.is_some() { &PLAN_MENU } else { &COMMIT_MENU });
    }

    /// Opens the menu of an editor tab, which becomes the active tab.
    pub(crate) fn open_tab_menu(&mut self, origin: Point, index: usize) {
        self.activate_tab(index);
        self.menu = Some(ContextMenu::for_tab(origin));
        self.request_redraw();
    }

    /// Keys while a menu is open: arrows choose, Enter runs, anything
    /// else closes it.
    pub(crate) fn menu_key(&mut self, press: &KeyPress) {
        let Some(menu) = &mut self.menu else {
            return;
        };

        match press.key {
            Key::Down => menu.move_selection(1),
            Key::Up => menu.move_selection(-1),
            Key::Enter => {
                if let Some(index) = menu.selected {
                    self.run_menu_item(index);
                }
            }
            _ => self.menu = None,
        }
    }

    /// A mouse press while a menu is open: runs the row under it, or
    /// closes the menu.
    pub(crate) fn click_menu(&mut self, target: Option<Target>) {
        match target {
            Some(Target::MenuRow(index)) => self.run_menu_item(index),
            Some(Target::MenuArea) => {}
            _ => self.menu = None,
        }
    }

    fn run_menu_item(&mut self, index: usize) {
        let action = self.menu.take().and_then(|menu| menu.items.get(index).map(|item| item.action.clone()));
        let done = match action {
            Some(MenuAction::Command(command)) => self.run_command(command, Value::Null).map(|_| ()).map_err(|error| error.to_string()),
            Some(MenuAction::SelectConfig(name)) => self.select_run_config(&name),
            Some(MenuAction::BuildVariant(variant)) => self.choose_build(variant, self.run.cpp.sanitize),
            Some(MenuAction::SqlDialect(dialect)) => self.set_sql_dialect(dialect),
            Some(MenuAction::Encoding(encoding)) => self.set_encoding(encoding),
            Some(MenuAction::LineEnding(ending)) => self.set_line_ending(ending),
            Some(MenuAction::Indentation(indent)) => self.set_indentation(indent),
            Some(MenuAction::MoreConfigs(language)) => {
                self.open_config_menu_showing(Some(language));
                Ok(())
            }
            Some(MenuAction::Heading) | None => Ok(()),
        };

        if let Err(error) = done {
            self.set_status(error);
        }
    }

    /// The shortcut of a menu row's command, shown on its right.
    pub(crate) fn menu_shortcut(&self, command: &str) -> String {
        self.shown_keys(command).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::Modifiers;
    use aide_workspace::MemoryFs;

    fn press(key: Key) -> KeyPress {
        KeyPress { key, modifiers: Modifiers::NONE, text: None }
    }

    #[test]
    fn the_menu_selects_its_row_and_runs_a_command_on_it() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/src/a.rs", "x")));
        ide.open_tree_menu(Point::new(5.0, 5.0), None);
        assert!(ide.menu.is_none(), "no folder is open");
        ide.open_folder("/w").unwrap();
        ide.open_tree_menu(Point::new(40.0, 90.0), Some("/w/src/a.rs".into()));
        assert_eq!((ide.tree.selected.as_deref(), &ide.focus), (Some("/w/src/a.rs"), &Focus::Tree));
        ide.menu_key(&press(Key::Up));
        assert_eq!(ide.menu.as_ref().unwrap().selected, Some(TREE_MENU.len() - 1));
        ide.menu_key(&press(Key::Down));
        ide.menu_key(&press(Key::Down));
        ide.menu_key(&press(Key::Down));
        ide.menu_key(&press(Key::Enter));
        assert!(ide.menu.is_none());
        assert_eq!(ide.popup.as_ref().map(|popup| popup.mode), Some(crate::popup::PopupMode::FindInFiles));
        assert_eq!(ide.search.scope.as_deref(), Some("/w/src"), "a file's menu searches its folder");
    }

    #[test]
    fn the_selector_lists_the_configurations_by_name_and_ends_with_the_dialog() {
        let fs = MemoryFs::new().with_file("/w/a.rs", "x").with_file(
            "/w/.aide/run.toml",
            "[[configuration]]\nname = \"Lint\"\ncommand = \"make lint\"\n\n[[configuration]]\nname = \"Docs\"\ncommand = \"make docs\"\n",
        );
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.tick();
        ide.open_config_menu();
        let rows = |ide: &Ide| ide.menu.as_ref().unwrap().items.iter().map(|item| (item.label.clone(), item.checked, item.separated)).collect::<Vec<_>>();
        let expected =
            [("Saved".into(), false, false), ("Lint".into(), true, false), ("Docs".into(), false, false), ("Edit Configurations...".into(), false, true)];
        assert_eq!(rows(&ide), expected);

        ide.click_menu(Some(Target::MenuRow(2)));
        assert!(ide.menu.is_none() && ide.run.running.is_none(), "choosing selects; nothing is started");
        assert_eq!((ide.run.selected.as_deref(), ide.status.as_str()), (Some("Docs"), "Run configuration: Docs"));
        ide.open_config_menu();
        assert_eq!(rows(&ide)[1..3], [("Lint".into(), false, false), ("Docs".into(), true, false)]);
        ide.click_menu(Some(Target::MenuRow(3)));
        assert_eq!(ide.modals.form.as_ref().map(|form| form.title.as_str()), Some("Run Configurations"), "the last row opens the dialog");
    }

    #[test]
    fn a_tab_menu_acts_on_the_tab_it_was_opened_for() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "x").with_file("/w/b.rs", "y")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide.open_file("/w/b.rs").unwrap();
        ide.open_tab_menu(Point::new(300.0, 50.0), 0);
        assert_eq!(ide.editors.active, Some(0));
        ide.click_menu(Some(Target::MenuRow(1)));
        assert!(ide.menu.is_none());
        assert_eq!((ide.editors.tabs.len(), ide.editors.title(0).as_str(), ide.status.as_str()), (1, "a.rs", "Closed 1 tab"));
    }

    #[test]
    fn other_keys_and_clicks_elsewhere_close_the_menu() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "x")));
        ide.open_folder("/w").unwrap();
        ide.open_tree_menu(Point::new(40.0, 90.0), None);
        assert_eq!(ide.tree.selected.as_deref(), Some("/w"));
        ide.click_menu(Some(Target::MenuArea));
        assert!(ide.menu.is_some());
        ide.click_menu(Some(Target::EditorText));
        assert!(ide.menu.is_none());
        ide.open_tree_menu(Point::new(40.0, 90.0), None);
        ide.menu_key(&press(Key::Escape));
        assert!(ide.menu.is_none());
    }
}
