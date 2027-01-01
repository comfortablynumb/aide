use crate::git::GitPick;
use crate::text_field::TextField;
use aide_workspace::fuzzy_score;

/// What a Search Everywhere row does when chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupAction {
    OpenFile(String),
    RunCommand(String),
    /// Select and start a run configuration by name.
    RunConfig(String),
    /// Go to a place in a file.
    Jump(crate::run::Location),
    /// Apply an offered quick fix (index into the stored actions).
    QuickFix(usize),
    /// Open a folder as a project.
    OpenProject(String),
    /// Accept (true) or decline the installer the debugger offers.
    DebugOffer(bool),
    /// Installs this tool.
    InstallTool(String),
    /// Shows the frames of this thread of the paused program.
    Thread(i64),
    /// Pastes this one of the texts copied last.
    Clip(usize),
    /// Removes a breakpoint on data.
    DropData(usize),
    /// Debug the running program with this id.
    Attach(u32),
    /// Use this branch or stash for what the list was opened for.
    Git(GitPick, String),
    /// Show this stored version beside the file.
    Version(String),
    /// Show this file beside the one the popup was opened for.
    Compare(String),
    /// Put this snippet at the carets.
    Snippet(String),
    /// Puts a piece of code around the selected lines.
    Surround(String),
    /// Talk to this agent (its id among the choices).
    Agent(String),
    /// Ask the agent this about the code at the caret.
    Ask(crate::ask::Subject, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupItem {
    pub label: String,
    /// Dimmed text on the right: a path or a shortcut.
    pub detail: String,
    pub action: PopupAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupMode {
    /// Files, actions and symbols together (Shift Shift).
    All,
    Files,
    /// The files used last.
    RecentFiles,
    Actions,
    /// Run configurations (not part of the Tab cycle).
    Configs,
    /// Symbols of the current file.
    Symbols,
    /// A one-line prompt for the new name of a symbol.
    Rename,
    /// One-line prompts: text to find in the file, in the project, and a line number.
    Find,
    /// Find with a second field: what goes in place of the text found.
    Replace,
    FindInFiles,
    /// Find in Files with a second field, like Replace.
    ReplaceInFiles,
    /// The marked lines of the project.
    Bookmarks,
    GoToLine,
    Commit,
    Checkout,
    /// Quick fixes offered at the caret.
    QuickFix,
    /// Symbols of the whole project, found by the language server.
    WorkspaceSymbols,
    /// One-line prompts of the Project tree.
    NewFile,
    /// The name of a new C header and source file.
    NewPair,
    NewFolder,
    RenamePath,
    /// Asks before deleting; what is typed is ignored.
    DeletePath,
    /// The same, for deleting without the trash.
    DeleteForever,
    /// Asks before discarding uncommitted changes; what is typed is ignored.
    Rollback,
    /// Question before the changes of the agent are undone.
    UndoAgentChanges,
    /// The branch of a new agent.
    NewWorktree,
    /// The message for what an agent did in its worktree.
    MergeWorktree,
    /// Question before a worktree is removed.
    RemoveWorktree,
    /// Asks before giving up a merge or rebase, or deleting a stash; what
    /// is typed is ignored.
    AbortGit,
    DropStash,
    /// A name for the changes put aside.
    Stash,
    /// The name of a branch that starts at a commit.
    NewBranch,
    /// The name of a tag at a commit, and its message.
    NewTag,
    /// Asks before deleting a tag; what is typed is ignored.
    DeleteTag,
    /// The first line of the message of a commit in a rebase.
    Reword,
    /// Branches or stashes to choose from.
    Git(GitPick),
    /// Earlier versions of a file.
    LocalHistory,
    /// Folders to open as a project: recent ones and those matching a typed path.
    OpenProject,
    /// A one-line prompt for the command of a new run configuration.
    AddRunConfig,
    /// What debugging needs and AIDE can install: do it, or not now.
    DebugOffer,
    /// The language servers that can be installed for the active file.
    ServerOffer,
    /// The threads of the paused program.
    Threads,
    /// The running programs, to debug one of them.
    Attach,
    /// The coding agents found on this computer.
    Agents,
    /// Questions for the agent about the code at the caret.
    AskAgent(crate::ask::Subject),
    /// A new value for the variable selected in the Debug tool window.
    SetValue,
    /// The condition of a breakpoint.
    BreakpointCondition,
    /// How often its line is passed before it stops, and what it logs.
    BreakpointHits,
    BreakpointLog,
    /// Every breakpoint of the project.
    Breakpoints,
    /// What was copied last.
    Clips,
    /// The snippets for the language of the file.
    Snippets,
    /// What can be put around the selected lines.
    Surround,
    /// Files to compare one with.
    Compare,
    /// The blocks beside one of the breadcrumbs.
    Crumbs,
}

/// The Search Everywhere popup: a query, ranked results and a selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub mode: PopupMode,
    pub query: TextField,
    pub items: Vec<PopupItem>,
    pub selected: usize,
}

impl PopupMode {
    /// True for one-line prompts, which have no result list.
    pub fn is_prompt(self) -> bool {
        self.is_tree_prompt()
            || matches!(
                self,
                PopupMode::AddRunConfig
                    | PopupMode::Rename
                    | PopupMode::Find
                    | PopupMode::Replace
                    | PopupMode::FindInFiles
                    | PopupMode::ReplaceInFiles
                    | PopupMode::GoToLine
                    | PopupMode::Commit
                    | PopupMode::Rollback
                    | PopupMode::UndoAgentChanges
                    | PopupMode::NewWorktree
                    | PopupMode::MergeWorktree
                    | PopupMode::RemoveWorktree
                    | PopupMode::AbortGit
                    | PopupMode::DropStash
                    | PopupMode::Stash
                    | PopupMode::NewBranch
                    | PopupMode::NewTag
                    | PopupMode::DeleteTag
                    | PopupMode::Reword
                    | PopupMode::Checkout
                    | PopupMode::SetValue
                    | PopupMode::BreakpointCondition
                    | PopupMode::BreakpointHits
                    | PopupMode::BreakpointLog
            )
    }

    /// What the prompt asks for and what Enter does.
    pub fn hints(self) -> (&'static str, &'static str) {
        match self {
            PopupMode::Rename => ("New name", "Enter renames every usage and saves the files; Shift+Enter lists the changes first"),
            PopupMode::Find => ("Text to find", "Enter selects the next match; F3 and Shift+F3 repeat. Alt+C case, Alt+W words, Alt+X regex"),
            PopupMode::Replace => ("Text to find", "Enter replaces the match and goes to the next, Ctrl+Enter replaces all. Tab changes field"),
            PopupMode::FindInFiles => {
                ("Text to find", "Enter lists every match in the Usages tool window. Tab edits the file mask; Alt+C case, Alt+W words, Alt+X regex")
            }
            PopupMode::ReplaceInFiles => ("Text to find", "Enter lists every match, then asks before replacing. Tab goes to the replacement and the file mask"),
            PopupMode::Bookmarks => ("Type to filter the bookmarks", "No line is marked: Toggle Bookmark marks the one of the caret"),
            PopupMode::NewFile => ("File name, e.g. util/text.rs", "Enter creates the file in the selected folder and opens it"),
            PopupMode::NewPair => ("Name without an ending, e.g. parser", "Enter creates parser.h and parser.c in the selected folder and opens them"),
            PopupMode::NewFolder => ("Folder name", "Enter creates the folder in the selected folder"),
            PopupMode::RenamePath => ("New name", "Enter renames the file or folder on disk"),
            PopupMode::DeletePath => ("Press Enter to delete, Escape to keep", TRASH_HINT),
            PopupMode::DeleteForever => ("Press Enter to delete for good, Escape to keep", "Enter deletes it from disk; this cannot be undone"),
            PopupMode::LocalHistory => ("Type to filter the versions", "No such version"),
            PopupMode::GoToLine => ("line or line:column", "Enter moves the caret"),
            PopupMode::AddRunConfig => (
                "Command line, e.g. cargo run -- --port 8080",
                "Enter adds it to .aide/run.toml and selects it; Edit Run Configurations has forms for folder, environment and more",
            ),
            PopupMode::RecentFiles => ("Type to filter the recent files", "No other file was open yet"),
            PopupMode::OpenProject => ("Folder, e.g. D:/work/app", "No such folder"),
            PopupMode::BreakpointCondition => ("Condition, e.g. i > 10 (empty: always stop)", "Enter keeps it; the program stops here only when it is true"),
            PopupMode::BreakpointHits => ("A number, e.g. 100 (empty: from the first time)", "Enter keeps it; the program stops here from that many passes on"),
            PopupMode::BreakpointLog => ("Message, e.g. i is {i} (empty: stop instead)", "Enter keeps it; the message is logged and the program runs on"),
            PopupMode::Breakpoints => ("Type to filter the breakpoints", "No breakpoint is set: click a line number to set one"),
            PopupMode::Crumbs => ("Type to filter", "Nothing of that name"),
            PopupMode::Compare => ("Type to find the file to compare with", "No such file"),
            PopupMode::Surround => ("Type to filter what goes around the lines", "Nothing for this kind of file"),
            PopupMode::Clips => ("Type to search what was copied last", "Nothing copied contains that"),
            PopupMode::Snippets => ("Type to filter the snippets", "There is no snippet for this kind of file"),
            PopupMode::SetValue => ("New value", "Enter changes the variable in the paused program"),
            PopupMode::Threads => ("Type to filter the threads", "No thread has that name"),
            PopupMode::Attach => ("Type a name or an id", "No such program is running"),
            PopupMode::Agents => ("Type to filter the agents", "No coding agent was found on this computer"),
            PopupMode::AskAgent(_) => ("Type a question, or choose one", "Type a question"),
            PopupMode::DebugOffer => ("Enter installs it in the Run tool window, then debugging starts", "Nothing to install"),
            PopupMode::ServerOffer => ("Enter installs the chosen one in the Terminal; Esc: not now", "Nothing to install"),
            _ => self.git_hints(),
        }
    }

    /// The same for what the Git tool window asks.
    fn git_hints(self) -> (&'static str, &'static str) {
        match self {
            PopupMode::Rollback => {
                ("Press Enter to roll back, Escape to keep the changes", "Enter restores the files from the last commit; their changes are lost")
            }
            PopupMode::UndoAgentChanges => {
                ("Press Enter to undo, Escape to keep the changes", "Enter gives the files the text they had before; new files go to the trash")
            }
            PopupMode::NewWorktree => ("Branch name, e.g. fix-login", "Enter makes a folder with that branch beside the project and starts an agent there"),
            PopupMode::MergeWorktree => {
                ("Commit message for the changes in the worktree", "Enter commits them and merges the branch into the one of the project folder")
            }
            PopupMode::RemoveWorktree => {
                ("Press Enter to remove the worktree, Escape to keep it", "Enter stops its agent and deletes the folder; a branch that is not merged stays")
            }
            PopupMode::AbortGit => {
                ("Press Enter to give it up, Escape to go on", "Enter puts files and branch back as they were before; conflicts resolved so far are lost")
            }
            PopupMode::DropStash => ("Press Enter to delete the stash, Escape to keep it", "Enter deletes the changes put aside; this cannot be undone"),
            PopupMode::Stash => ("What the changes are (may stay empty)", "Enter puts the changes of tracked files aside; Unstash brings them back"),
            PopupMode::NewBranch => ("Branch name", "Enter creates the branch at the selected commit and switches to it"),
            PopupMode::NewTag => {
                ("Name, e.g. v1.2.0; a message may follow", "Enter names the selected commit; with a message the tag keeps who made it and when")
            }
            PopupMode::DeleteTag => ("Press Enter to delete the tag, Escape to keep it", "Enter deletes the name; the commit stays"),
            PopupMode::Reword => ("Commit message", "Enter keeps it for the rebase; only the first line changes"),
            PopupMode::Git(_) => ("Type to filter the list", "Nothing of that name"),
            PopupMode::Commit => ("Commit message", "Enter commits the staged files, or all changed tracked files when nothing is staged"),
            PopupMode::Checkout => ("Branch name", "Enter switches to the branch; start with + to create it"),
            _ => ("Type to search", "Nothing found"),
        }
    }
}

#[cfg(windows)]
const TRASH_HINT: &str = "Enter moves it to the Recycle Bin, where it can be restored from";
#[cfg(not(windows))]
const TRASH_HINT: &str = "Enter moves it to the Trash, where it can be put back from";

/// The titles of what the Git tool window asks.
fn git_title(mode: PopupMode) -> &'static str {
    match mode {
        PopupMode::Rollback => "Rollback Changes",
        PopupMode::UndoAgentChanges => "Undo the Agent's Changes",
        PopupMode::NewWorktree => "New Agent in a Worktree",
        PopupMode::MergeWorktree => "Merge the Agent's Worktree",
        PopupMode::RemoveWorktree => "Remove the Agent's Worktree",
        PopupMode::AbortGit => "Abort Merge or Rebase",
        PopupMode::DropStash => "Drop Stash",
        PopupMode::Stash => "Stash Changes",
        PopupMode::NewBranch => "New Branch",
        PopupMode::NewTag => "New Tag",
        PopupMode::DeleteTag => "Delete Tag",
        PopupMode::Reword => "Reword Commit",
        PopupMode::Git(pick) => pick.title(),
        PopupMode::Commit => "Commit",
        PopupMode::Checkout => "Checkout Branch",
        _ => "",
    }
}

pub const POPUP_ROWS: usize = 14;

impl Popup {
    pub fn new(mode: PopupMode) -> Self {
        Self { mode, query: TextField::default(), items: Vec::new(), selected: 0 }
    }

    pub fn title(&self) -> &'static str {
        match self.mode {
            PopupMode::All => "Search Everywhere",
            PopupMode::Files => "Go to File",
            PopupMode::Actions => "Find Action",
            PopupMode::Configs => "Run Configuration",
            PopupMode::Symbols => "File Structure",
            PopupMode::Rename => "Rename",
            PopupMode::RecentFiles => "Recent Files",
            PopupMode::Find => "Find",
            PopupMode::Replace => "Replace",
            PopupMode::FindInFiles => "Find in Files",
            PopupMode::ReplaceInFiles => "Replace in Files",
            PopupMode::Bookmarks => "Bookmarks",
            PopupMode::GoToLine => "Go to Line",
            PopupMode::QuickFix => "Context Actions",
            PopupMode::Threads => "Threads",
            PopupMode::Attach => "Attach to Process",
            PopupMode::Agents => "Choose Agent",
            PopupMode::AskAgent(_) => "Ask Agent",
            PopupMode::SetValue => "Set Value",
            PopupMode::BreakpointCondition => "Breakpoint Condition",
            PopupMode::BreakpointHits => "Breakpoint Hit Count",
            PopupMode::BreakpointLog => "Breakpoint Log Message",
            PopupMode::Breakpoints => "Breakpoints",
            PopupMode::Clips => "Paste from History",
            PopupMode::Snippets => "Insert Snippet",
            PopupMode::Surround => "Surround With",
            PopupMode::Compare => "Compare With",
            PopupMode::Crumbs => "Go to",
            PopupMode::WorkspaceSymbols => "Go to Symbol",
            PopupMode::NewFile => "New File",
            PopupMode::NewPair => "New C Header and Source",
            PopupMode::NewFolder => "New Folder",
            PopupMode::RenamePath => "Rename",
            PopupMode::DeletePath => "Delete",
            PopupMode::DeleteForever => "Delete Permanently",
            PopupMode::LocalHistory => "Local History",
            PopupMode::OpenProject => "Open Project",
            PopupMode::AddRunConfig => "Add Run Configuration",
            PopupMode::DebugOffer => "Debugging Needs a Tool",
            PopupMode::ServerOffer => "Install a Language Server",
            mode => git_title(mode),
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.items.is_empty() {
            return;
        }

        let last = self.items.len() as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
    }

    pub fn chosen(&self) -> Option<&PopupItem> {
        self.items.get(self.selected)
    }

    /// First row shown so that the selection stays visible.
    pub fn first_visible(&self) -> usize {
        self.selected.saturating_sub(POPUP_ROWS - 1)
    }
}

/// Ranks `(title, detail, command id)` entries against `query`.
pub fn rank_commands(query: &str, commands: &[(String, String, String)], limit: usize) -> Vec<PopupItem> {
    let mut scored: Vec<(i32, &(String, String, String))> =
        commands.iter().filter_map(|command| fuzzy_score(query, &command.0).map(|found| (found.score, command))).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1 .0.cmp(&b.1 .0)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, (title, detail, id))| PopupItem { label: title.clone(), detail: detail.clone(), action: PopupAction::RunCommand(id.clone()) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_and_limits_commands() {
        let commands = vec![
            ("Save All".to_string(), "Ctrl+S".to_string(), "file.save_all".to_string()),
            ("Select All".to_string(), String::new(), "editor.select_all".to_string()),
            ("Undo".to_string(), String::new(), "editor.undo".to_string()),
        ];
        let items = rank_commands("sav", &commands, 10);
        assert_eq!(items[0].action, PopupAction::RunCommand("file.save_all".into()));
        assert_eq!(rank_commands("all", &commands, 1).len(), 1);
        assert_eq!(rank_commands("", &commands, 10).len(), 3);
    }

    #[test]
    fn selection_is_clamped_and_scrolls() {
        let mut popup = Popup::new(PopupMode::All);
        popup.move_selection(3);
        assert_eq!(popup.selected, 0);
        popup.items = (0..30).map(|i| PopupItem { label: i.to_string(), detail: String::new(), action: PopupAction::OpenFile(i.to_string()) }).collect();
        popup.move_selection(20);
        assert_eq!(popup.selected, 20);
        assert_eq!(popup.first_visible(), 20 - (POPUP_ROWS - 1));
        popup.move_selection(100);
        assert_eq!(popup.selected, 29);
    }
}
