use crate::term_session::TermPlace;
use aide_ui::DockSide;

/// What a mouse position refers to. Recorded while painting.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Text area of the active editor.
    EditorText,
    /// The scroll bar of the active editor.
    Scrollbar,
    /// A line kept at the top of the text: the header of a block in view.
    Pinned(usize),
    /// The file, or a block around the caret, in the breadcrumb bar.
    Crumb(Option<usize>),
    /// The rendered view of a Markdown file.
    MarkdownView,
    /// A link in it, by its number.
    MarkdownLink(usize),
    /// The editor pane without keyboard focus, when the editor is split.
    OtherPane,
    /// Gutter of the active editor at a buffer line.
    Gutter(usize),
    /// The run marker of an entry point (index into the entry cache).
    GutterRun(usize),
    Tab(usize),
    TabClose(usize),
    /// The pin of a pinned tab, in place of its close button.
    TabPin(usize),
    /// The tab of the Compare page, and its background.
    CompareTab,
    /// The tab of the Profile page, the page, a call in its flame graph
    /// and a row of its list.
    ProfileTab,
    ProfilePage,
    ProfileFrame(usize),
    ProfileRow(usize),
    ComparePage,
    /// The merge view: its background, an arrow that takes a version into
    /// the result, and the cross that takes neither.
    MergePage,
    MergeTake {
        chunk: usize,
        side: aide_vcs::MergeSide,
    },
    MergeNeither(usize),
    /// A picture shown in place of text.
    PictureArea,
    /// The file in small beside the scroll bar.
    Minimap,
    /// A row of the project tree.
    TreeRow(String),
    TreeArea,
    /// A tool window button on a stripe.
    Stripe(String),
    /// A toolbar button that runs a command.
    Command(String),
    /// A recent project in the empty editor area: its folder.
    OpenProject(String),
    PopupRow(usize),
    PopupArea,
    /// The draggable edge of a docked panel.
    Splitter(DockSide),
    /// A row of a list-style tool window (problems, run output, ...).
    PanelRow {
        window: String,
        index: usize,
    },
    PanelArea(String),
    /// A usage count after a declaration (offset of the function name).
    Lens(usize),
    /// A tab in a panel header that brings its tool window forward.
    PanelTab(String),
    /// A row of the context menu.
    MenuRow(usize),
    MenuArea,
    /// A row of the Preferences dialog, and its previous/next arrows.
    PrefRow(usize),
    PrefStep {
        row: usize,
        forward: bool,
    },
    PrefClose,
    /// A row of the shortcut list in Preferences, and its filter field.
    ShortcutRow(usize),
    ShortcutFilter,
    /// A node of the Preferences category tree.
    PrefCategory(usize),
    /// The title bar of a floating window; dragging it moves the window.
    ModalTitle(crate::modal::Modal),
    /// The memory reading in the status bar.
    MemoryMeter,
    PrefArea,
    PrefBackdrop,
    /// A toggle of the find prompts (case, words, regex).
    SearchOption(crate::search_form::SearchOption),
    /// A text field of the find prompts: the file mask, or the text.
    SearchField {
        mask: bool,
    },
    /// The replacement field of the Replace prompt, and its buttons.
    SearchReplacement,
    ReplaceButton {
        all: bool,
    },
    /// The text of a field; what else a press there does is up to the
    /// place the field is in.
    TextField(crate::fields::FieldId),
    /// The Debug tool window: a view tab, a frame, a line of the tree
    /// and its arrow, the expression field, the edge between frames and
    /// tree, the thread chooser, and the background of a list.
    DebugView(crate::debug::DebugView),
    DebugFrame(usize),
    DebugLine(usize),
    DebugArrow(usize),
    DebugInput,
    DebugSplitter,
    DebugThread,
    /// A machine instruction.
    DebugInstruction(usize),
    DebugPane(crate::debug::DebugPane),
    /// The Git tool window: a tab, a row of the tree with its arrow and
    /// its checkbox, a commit, the message field, the edge between the
    /// two halves, and the background of a half.
    GitTab(crate::git::GitTab),
    GitRow(usize),
    GitArrow(usize),
    GitCheck(usize),
    GitCommitRow(usize),
    /// What becomes of a commit in the plan of a rebase.
    GitPlanStep(usize),
    /// Beside a change of the diff: into the next commit, or undone.
    GitStageChange(usize),
    GitRollbackChange(usize),
    /// The same for a change of the agent.
    AgentKeepChange(usize),
    AgentUndoChange(usize),
    GitMessage,
    GitSplitter,
    GitPane(crate::git::GitPane),
    /// The Agent tab of the tab row, and on its page: the background, a
    /// row that can be clicked, the message field, an agent to choose.
    AgentTab,
    AgentArea,
    /// One of several agents, and what can be done with its worktree.
    AgentMember(usize),
    AgentWorktree,
    /// The Terminal tool window: a tab (`None` is Commands), its close
    /// button, and the terminal itself.
    TermTab(Option<usize>),
    TermTabClose(usize),
    /// The screen of a program in a tool window.
    TermArea(TermPlace),
    /// The list of tests in the Run window: a row, the button that runs
    /// it again, the edge to the output, and the background.
    TestRow(usize),
    TestAgain(usize),
    /// A row of the GitHub tab: the pull request, a workflow or a check.
    GitHubRow(usize),
    TestSplitter,
    TestPane,
    /// The bar that asks what to do with a file changed outside AIDE.
    DiskBar,
    /// A button beside a merge conflict: the version it keeps.
    Conflict {
        index: usize,
        keep: aide_vcs::Keep,
    },
    /// The button beside it that asks the agent.
    ConflictQuestion(usize),
    /// The arrow or the mark that folds and unfolds the block of a line.
    Fold(usize),
    /// The arrow of a row of the call hierarchy.
    CallArrow(usize),
    /// The box of a file in the preview of a rename.
    PreviewCheck(usize),
    /// The mark of a line changed since the last commit.
    ChangeMark(usize),
    AgentRow(usize),
    AgentInput,
    AgentChoice(usize),
    /// A form dialog: a row, the arrows of a choice, an entry of the
    /// list on the left, a button, the close button and the backgrounds.
    FormField(usize),
    FormStep {
        field: usize,
        forward: bool,
    },
    FormSide(usize),
    /// A suggestion listed under a text field.
    FormOption(usize),
    FormButton(usize),
    FormClose,
    FormArea,
    FormBackdrop,
}

impl Target {
    /// Whether the mouse is over text that it can select.
    pub fn is_text(&self) -> bool {
        matches!(self, Target::EditorText | Target::OtherPane | Target::MarkdownView | Target::TextField(_))
    }

    /// Whether the target is a part of the Debug tool window.
    pub fn is_debug(&self) -> bool {
        matches!(
            self,
            Target::DebugView(_)
                | Target::DebugFrame(_)
                | Target::DebugLine(_)
                | Target::DebugArrow(_)
                | Target::DebugInput
                | Target::DebugSplitter
                | Target::DebugThread
                | Target::DebugInstruction(_)
                | Target::DebugPane(_)
        )
    }

    /// Whether the target is a part of the Git tool window.
    pub fn is_git(&self) -> bool {
        let row = matches!(self, Target::GitRow(_) | Target::GitArrow(_) | Target::GitCheck(_) | Target::GitCommitRow(_) | Target::GitPlanStep(_));
        let row = row || matches!(self, Target::GitHubRow(_));
        let change = matches!(self, Target::GitStageChange(_) | Target::GitRollbackChange(_) | Target::AgentKeepChange(_) | Target::AgentUndoChange(_));
        row || change || matches!(self, Target::GitTab(_) | Target::GitMessage | Target::GitSplitter | Target::GitPane(_))
    }

    /// Whether the target is the Agent tab or a part of its page.
    pub fn is_agent(&self) -> bool {
        let page = matches!(self, Target::AgentTab | Target::AgentArea | Target::AgentRow(_) | Target::AgentInput | Target::AgentChoice(_));
        page || matches!(self, Target::AgentMember(_) | Target::AgentWorktree)
    }

    /// Whether the target is a part of the list of tests.
    pub fn is_tests(&self) -> bool {
        matches!(self, Target::TestRow(_) | Target::TestAgain(_) | Target::TestSplitter | Target::TestPane)
    }

    /// Whether the target is a part of a form dialog.
    pub fn is_form(&self) -> bool {
        let part = matches!(self, Target::FormField(_) | Target::FormStep { .. } | Target::FormSide(_) | Target::FormButton(_) | Target::FormOption(_));
        part || matches!(self, Target::FormClose | Target::FormArea | Target::FormBackdrop)
    }

    /// Whether the widget lights up under the mouse: buttons, tabs,
    /// rows and the edges panels are resized by do; text areas and
    /// backgrounds do not.
    pub fn highlights(&self) -> bool {
        !matches!(
            self,
            Target::EditorText
                | Target::Scrollbar
                | Target::OtherPane
                | Target::ComparePage
                | Target::ProfilePage
                | Target::MergePage
                | Target::PictureArea
                | Target::Minimap
                | Target::Gutter(_)
                | Target::TreeArea
                | Target::PopupArea
                | Target::PanelArea(_)
                | Target::MenuArea
                | Target::PrefArea
                | Target::PrefBackdrop
                | Target::FormArea
                | Target::FormBackdrop
                | Target::ModalTitle(_)
                | Target::SearchField { .. }
                | Target::SearchReplacement
                | Target::TextField(_)
                | Target::DebugInput
                | Target::DebugArrow(_)
                | Target::DebugPane(_)
                | Target::AgentArea
                | Target::AgentInput
                | Target::TermArea(_)
                | Target::TestPane
                | Target::DiskBar
                | Target::GitMessage
                | Target::GitArrow(_)
                | Target::GitPane(_)
        )
    }
}
