//! Turns input events into commands and editor actions.

use crate::ask::Subject;
use crate::fields::FieldId;
use crate::hints::HintedLine;
use crate::ide::{Focus, Ide};
use crate::popup::{PopupAction, PopupMode};
use crate::target::Target;
use crate::term_session::TermPlace;
use crate::text_field::FieldKey;
use aide_editor::{Corner, EditorAction, RowAt};
use aide_text::RopeExt;
use aide_ui::{DockSide, InputEvent, Key, KeyPress, Modifiers, MouseButton, Point, Resolution, Stroke};
use serde_json::Value;

const DOUBLE_SHIFT_MS: u64 = 450;

impl Ide {
    /// Routes an event from the window or from an agent;
    /// [`Ide::handle_input`] is the way in.
    pub(crate) fn dispatch_input(&mut self, event: InputEvent) {
        self.editors.clamp_views();

        if matches!(event, InputEvent::Key(_) | InputEvent::MouseDown { .. } | InputEvent::Scroll { .. }) {
            self.note_use();
            self.used_instance();
        }

        match event {
            InputEvent::Key(press) => self.on_key(press),
            InputEvent::ShiftTap => self.on_shift_tap(),
            InputEvent::MouseDown { position, button, clicks, modifiers } => {
                self.on_mouse_down(MouseDown { position, button, clicks, modifiers });
            }
            InputEvent::MouseUp { button, .. } => {
                self.release_carry(button);
                self.release_mouse();
            }
            InputEvent::MouseMove { position } => return self.on_mouse_move(position),
            InputEvent::Modifiers(modifiers) => return self.hold_modifiers(modifiers),
            InputEvent::Scroll { position, dx, dy } => {
                self.quiet_hover();
                self.lsp.hover = None;
                self.scroll_sideways(position, dx.round() as isize);
                self.on_scroll(position, dy);
            }
            InputEvent::Zoom(steps) => self.zoom(Some(steps)),
            InputEvent::DropFile(path) => self.drop_path(&path),
            InputEvent::Compose(text) => self.input.composing = text,
            InputEvent::Resize { width, height } => self.size = Point::new(width, height),
            InputEvent::Focus(focused) => self.on_focus(focused),
        }

        self.refresh_link();
        self.request_redraw();
    }

    /// AIDE got the keyboard, or another program did.
    fn on_focus(&mut self, focused: bool) {
        self.input.pending_strokes.clear();
        self.focused_instance(focused);
        self.os.tree_watch.in_front(focused);

        if focused {
            self.look_for_missing_servers();
            self.news_seen();
            self.back_from_elsewhere();
        } else {
            self.hold_modifiers(Modifiers::NONE);
            self.auto_save();
        }
    }

    fn contexts(&self) -> &'static [&'static str] {
        match self.focus {
            Focus::Editor => &["editor"],
            Focus::Tree => &["tree"],
            Focus::Popup => &["popup"],
            Focus::Panel(_) => &["panel"],
        }
    }

    /// Gives a key to the dialog, menu or popup that is open.
    fn overlay_key(&mut self, press: &KeyPress) -> bool {
        if self.modals.form.is_some() {
            self.form_key(press);
        } else if self.prefs.is_some() {
            self.prefs_key(press);
        } else if self.menu.is_some() {
            self.menu_key(press);
        } else if self.popup.is_none() {
            return false;
        } else if !self.search_form_key(press) {
            self.popup_key(press);
        }

        true
    }

    fn on_key(&mut self, press: KeyPress) {
        self.tooltip_dismiss();
        self.input.last_shift_tap_ms = None;
        self.lsp.hover = None;
        self.quiet_hover();

        if self.cancel_carry() || self.overlay_key(&press) {
            return;
        }

        let handled = self.completion_key(&press)
            || self.agent_key(&press)
            || self.terminal_key(&press)
            || self.test_key(&press)
            || self.console_key(&press)
            || self.preview_key(&press)
            || self.debug_key(&press)
            || self.git_key(&press)
            || self.compare_key(&press)
            || self.profile_key(&press);

        if handled || self.markdown_key(&press) || self.merge_key(&press) || self.picture_key(&press) {
            return;
        }

        let had_prefix = !self.input.pending_strokes.is_empty();
        self.input.pending_strokes.push(Stroke::Key { key: press.key, modifiers: press.modifiers });

        match self.keymap.resolve(&self.input.pending_strokes, self.contexts()) {
            Resolution::Command(command) => {
                self.input.pending_strokes.clear();
                self.run_bound(&command);
            }
            Resolution::Pending => self.set_status("Waiting for the second key of the shortcut…"),
            Resolution::Unbound => {
                self.input.pending_strokes.clear();

                if !had_prefix {
                    self.type_text(&press);
                }
            }
        }
    }

    fn run_bound(&mut self, command: &str) {
        if self.markdown_command(command) {
            return;
        }

        // The rendered view of a Markdown file has no caret to edit at.
        if command.starts_with("editor.") && self.markdown_previewed().is_some() && self.focus == Focus::Editor {
            return self.set_status("This is the rendered view; Escape returns to the text");
        }

        if command.starts_with("editor.") && self.picture_shown().is_some() && self.focus == Focus::Editor {
            return self.set_status("An image has no text to edit");
        }

        if command.starts_with("editor.") && self.merge_shown().is_some() && self.focus == Focus::Editor {
            return self.set_status("Edit as Text puts the result into the editor");
        }

        if let Err(error) = self.run_command(command, Value::Null) {
            self.set_status(error.to_string());
        }

        if self.lsp.signature.is_some() && command != "editor.parameter_info" {
            match command.starts_with("editor.") && command != "editor.collapse_selections" {
                true => self.signature_after_edit(None),
                false => self.lsp.signature = None,
            }
        }

        if self.lsp.completion.is_some() {
            match command.starts_with("editor.") {
                true => self.completion_after_edit(None),
                false => self.lsp.completion = None,
            }
        }
    }

    fn type_text(&mut self, press: &KeyPress) {
        if self.focus != Focus::Editor {
            return;
        }

        if let Some(text) = &press.text {
            self.edit(EditorAction::Insert(text.clone()));
            self.completion_after_edit(Some(text));
            self.signature_after_edit(Some(text));
        }
    }

    /// Acts on the text entered into a one-line prompt.
    fn finish_prompt(&mut self, mode: PopupMode, text: &str) {
        let query = self.search.query(text);
        let result = match mode {
            mode if mode.is_tree_prompt() => self.finish_tree_prompt(mode, text),
            PopupMode::Rename => {
                self.finish_rename(text, false);
                Ok(())
            }
            PopupMode::Find | PopupMode::Replace => self.find_in_file(&query, true).map(|_| ()),
            PopupMode::FindInFiles => self.search_project(&self.search.file_search(text)),
            PopupMode::ReplaceInFiles => {
                let (search, replacement) = (self.search.file_search(text), self.search.replacement.to_string());
                self.search_to_replace(&search, (&replacement, true))
            }
            PopupMode::GoToLine => self.go_to_line(text),
            PopupMode::AddRunConfig => self.add_run_config_from_prompt(text),
            PopupMode::Commit => self.vcs_commit(text, None).map(|_| ()),
            PopupMode::Rollback => self.finish_rollback(),
            PopupMode::UndoAgentChanges => self.finish_undo_agent_changes(),
            PopupMode::NewWorktree => self.new_worktree(text),
            PopupMode::MergeWorktree => self.merge_worktree(Some(text)),
            PopupMode::RemoveWorktree => self.remove_worktree(),
            PopupMode::AbortGit => self.abort_git(),
            PopupMode::Stash => self.stash_changes(text),
            PopupMode::NewBranch => self.finish_branch_at(text),
            PopupMode::NewTag => self.finish_tag(text),
            PopupMode::DeleteTag => self.finish_delete_tag(),
            PopupMode::Reword => self.finish_reword(text),
            PopupMode::DropStash => self.use_stash(aide_vcs::StashUse::Drop, self.vcs.ui.dropping),
            PopupMode::SetValue => self.set_selected_value(text),
            PopupMode::BreakpointCondition => self.finish_breakpoint_condition(text),
            PopupMode::BreakpointHits | PopupMode::BreakpointLog => self.finish_breakpoint(mode, text),
            PopupMode::Checkout => {
                let name = text.trim();
                self.git_change(&aide_vcs::checkout_args(name.trim_start_matches('+'), name.starts_with('+'))).map(|_| ())
            }
            _ => Ok(()),
        };

        if let Err(error) = result {
            self.set_status(error);
        }
    }

    fn on_shift_tap(&mut self) {
        let now = self.services.clock.now_ms();
        let is_double = self.input.last_shift_tap_ms.is_some_and(|last| now.saturating_sub(last) <= DOUBLE_SHIFT_MS);
        self.input.last_shift_tap_ms = if is_double { None } else { Some(now) };

        if is_double {
            if let Resolution::Command(command) = self.keymap.resolve(&[Stroke::DoubleShift], self.contexts()) {
                self.run_bound(&command);
            }
        }
    }

    fn popup_key(&mut self, press: &KeyPress) {
        let Some(popup) = &mut self.popup else {
            return;
        };

        match press.key {
            Key::Escape => self.close_popup(),
            Key::Up => popup.move_selection(-1),
            Key::Down => popup.move_selection(1),
            Key::PageUp => popup.move_selection(-10),
            Key::PageDown => popup.move_selection(10),
            Key::Enter if popup.mode == PopupMode::Rename && press.modifiers.shift => {
                let name = popup.query.to_string();
                self.close_popup();
                self.finish_rename(&name, true);
            }
            Key::Enter if popup.mode.is_prompt() => {
                let (mode, text) = (popup.mode, popup.query.to_string());
                self.close_popup();
                self.finish_prompt(mode, &text);
            }
            Key::Enter => self.choose_popup_item(),
            Key::Tab if popup.mode == PopupMode::OpenProject => self.complete_project_path(),
            Key::Tab => self.cycle_popup_mode(),
            _ => {
                if self.type_in(FieldId::Query, press) == FieldKey::Changed {
                    crate::commands::refresh_popup(self);
                    self.preview_find();
                }
            }
        }
    }

    pub(crate) fn close_popup(&mut self) {
        self.popup = None;
        (self.search.editing_mask, self.search.editing_replacement) = (false, false);
        self.focus = self.main_focus();
    }

    /// Who gets the keyboard back when a popup or tool window closes: the
    /// page that covers the editors, or the editor.
    pub(crate) fn main_focus(&self) -> Focus {
        match (self.agent.page.shown, self.editors.compare.shown, self.profile.page.shown) {
            (true, ..) => Focus::Panel("agent".into()),
            (_, true, _) => Focus::Panel("compare".into()),
            (.., true) => Focus::Panel("profile".into()),
            _ => Focus::Editor,
        }
    }

    fn cycle_popup_mode(&mut self) {
        let Some(popup) = &mut self.popup else {
            return;
        };
        popup.mode = match popup.mode {
            PopupMode::All => PopupMode::Files,
            PopupMode::Files => PopupMode::Actions,
            PopupMode::Actions => PopupMode::All,
            other => other,
        };
        crate::commands::refresh_popup(self);
    }

    pub(crate) fn choose_popup_item(&mut self) {
        let Some(action) = self.popup.as_ref().and_then(|popup| popup.chosen()).map(|item| item.action.clone()) else {
            return;
        };
        let in_git = self.popup.as_ref().is_some_and(|popup| matches!(popup.mode, PopupMode::AskAgent(Subject::Change | Subject::Commit)));
        self.close_popup();

        // What is asked about is selected there.
        if in_git {
            self.focus_git(crate::git::GitPane::List);
        }

        let opens_file = matches!(action, PopupAction::OpenFile(_) | PopupAction::Jump(_));
        let result = match action {
            PopupAction::OpenFile(path) => self.open_file(&path).map(|_| ()).map_err(|error| error.to_string()),
            PopupAction::RunCommand(id) => self.run_command(&id, Value::Null).map(|_| ()).map_err(|error| error.to_string()),
            PopupAction::Jump(location) => self.open_location(&location).map_err(|error| error.to_string()),
            PopupAction::RunConfig(name) => crate::commands::start_named(self, &name).map_err(|error| error.to_string()),
            PopupAction::QuickFix(index) => self.apply_code_action(index).map(|_| ()),
            PopupAction::OpenProject(folder) => self.open_project(&folder).map(|_| ()),
            PopupAction::InstallTool(name) => {
                self.run_command("toolchain.install", serde_json::json!({ "tool": name })).map(|_| ()).map_err(|error| error.to_string())
            }
            PopupAction::DebugOffer(true) => self.accept_debug_offer().map(|_| ()),
            PopupAction::DebugOffer(false) => {
                self.decline_debug_offer();
                Ok(())
            }
            PopupAction::Thread(id) => self.select_thread(id),
            PopupAction::Clip(index) => self.paste_clip(index),
            PopupAction::DropData(index) => self.drop_data_breakpoint(index),
            PopupAction::Attach(pid) => self.attach_to(pid),
            PopupAction::Agent(id) => self.select_agent(&id),
            PopupAction::Ask(subject, question) => self.ask(subject, &question),
            PopupAction::Git(pick, value) => self.choose_git_pick(pick, &value),
            PopupAction::Version(stored) => self.compare_version(&stored),
            PopupAction::Compare(path) => self.compare_chosen(&path),
            PopupAction::Snippet(name) => self.insert_snippet(&name, 0),
            PopupAction::Surround(name) => self.surround_with(&name),
        };

        match result {
            Err(message) => self.set_status(message),
            // The file that was asked for is shown, not kept behind the Agent page.
            Ok(()) if opens_file => self.focus = Focus::Editor,
            Ok(()) => {}
        }
    }
}

struct MouseDown {
    position: Point,
    button: MouseButton,
    clicks: u8,
    modifiers: Modifiers,
}

impl Ide {
    /// Gives a press to whatever is open above the window: the
    /// Preferences dialog, a context menu, or a popup the press missed
    /// (which closes it). True when the press was used up.
    fn click_overlay(&mut self, target: &Option<Target>, position: Point) -> bool {
        let in_popup = matches!(
            target,
            Some(
                Target::PopupRow(_)
                    | Target::PopupArea
                    | Target::SearchOption(_)
                    | Target::SearchField { .. }
                    | Target::SearchReplacement
                    | Target::ReplaceButton { .. }
            )
        );

        if let Some(Target::ModalTitle(_)) = target {
            // Holding a title bar moves its window.
            self.input.dragging = target.clone();
            self.modals.start_drag(position);
        } else if self.modals.form.is_some() {
            self.click_form(target.clone());
        } else if self.prefs.is_some() {
            self.click_prefs(target.clone());
        } else if self.menu.is_some() {
            self.click_menu(target.clone());
        } else if self.popup.is_some() && !in_popup {
            self.close_popup();
        } else {
            return false;
        }

        true
    }

    fn on_mouse_down(&mut self, down: MouseDown) {
        let field = self.field_at(down.position).filter(|_| down.button == MouseButton::Left);
        self.press_target(&down);

        if let Some(field) = field {
            self.click_field(field, (down.position, down.clicks, down.modifiers.shift));
        }
    }

    fn press_target(&mut self, down: &MouseDown) {
        self.dismiss_assist();
        let target = self.target_at(down.position);

        self.tooltip_dismiss();
        self.input.pressed = target.clone().filter(|target| down.button == MouseButton::Left && target.highlights());

        if self.click_overlay(&target, down.position) || (down.button == MouseButton::Left && self.follow_term_link()) {
            return;
        }

        match (down.button, target) {
            (MouseButton::Right, target) => self.right_click(target, down.position),
            (MouseButton::Middle, Some(Target::Tab(index) | Target::TabClose(index) | Target::TabPin(index))) => self.ask_close_tab(index),
            (MouseButton::Middle, Some(Target::TermTab(Some(index)) | Target::TermTabClose(index))) => self.close_shell_tab(index),
            (MouseButton::Middle, _) => {}
            (MouseButton::Left, target) => self.left_click(target, down),
        }
    }

    fn left_click(&mut self, target: Option<Target>, down: &MouseDown) {
        if target == Some(Target::AgentArea) {
            self.press_terminal(TermPlace::Agent, down.position, down.clicks);
        }

        if self.click_tests(&target, down.clicks) || self.click_debug(&target, down.clicks) || self.click_git(&target, down.clicks) || self.click_agent(&target)
        {
            return;
        }

        match target {
            Some(Target::EditorText) => self.click_editor(down),
            Some(Target::Scrollbar) => self.press_scrollbar(down.position),
            Some(Target::Minimap) => self.press_minimap(down.position),
            Some(Target::Pinned(_) | Target::Crumb(_)) => self.click_outline(target),
            Some(Target::MarkdownView | Target::MarkdownLink(_)) => self.press_markdown((target, down.clicks), down.position, down.modifiers.shift),
            Some(Target::PictureArea) => self.focus = Focus::Editor,
            Some(Target::OtherPane) => {
                self.focus_other_pane();
                self.click_editor(down);
            }
            Some(Target::Gutter(_) | Target::GutterRun(_) | Target::ChangeMark(_) | Target::Fold(_) | Target::Lens(_)) => {
                self.click_mark(target, down.position)
            }
            Some(Target::Conflict { .. } | Target::ConflictQuestion(_)) => self.click_mark(target, down.position),
            Some(Target::GitPlanStep(index)) => self.open_commit_menu(down.position, index),
            Some(Target::ProfileFrame(_) | Target::ProfileRow(_) | Target::ProfilePage) => self.click_profile(target, down.clicks),
            Some(Target::ComparePage) => self.click_compare(down.position, down.clicks),
            Some(Target::MergePage | Target::MergeTake { .. } | Target::MergeNeither(_)) => self.click_merge(target),
            Some(Target::PanelTab(window)) => self.show_panel(&window),
            Some(Target::TermTab(_) | Target::TermTabClose(_) | Target::TermArea(_)) => self.click_shell(target, down),
            Some(Target::Tab(_) | Target::TabPin(_) | Target::TabClose(_) | Target::CompareTab | Target::ProfileTab) => self.click_tab(target, down.clicks),
            Some(Target::TreeRow(path)) => self.press_tree_row(path, (down.position, down.clicks)),
            Some(Target::TreeArea) => self.focus = Focus::Tree,
            Some(Target::Stripe(id)) => crate::commands::toggle_tool_window(self, &id),
            Some(Target::Command(command)) => self.run_bound(&command),
            Some(Target::OpenProject(folder)) => self.open_recent_project(&folder),
            Some(Target::PopupRow(index)) => self.click_popup_row(index),
            Some(Target::Splitter(side)) => self.click_splitter(side, down.clicks),
            Some(Target::PanelRow { window, index }) => self.click_panel_row(&window, (index, down.modifiers.shift)),
            Some(Target::CallArrow(index)) => self.toggle_call_row(index),
            Some(Target::PreviewCheck(file)) => self.toggle_previewed(file),
            Some(Target::PanelArea(window)) => self.focus = Focus::Panel(window),
            Some(Target::SearchOption(_) | Target::SearchField { .. } | Target::SearchReplacement | Target::ReplaceButton { .. }) => self.click_search(target),
            Some(Target::PopupArea | Target::MenuRow(_) | Target::MenuArea | Target::ModalTitle(_) | Target::MemoryMeter | Target::DiskBar) | None => {}
            Some(Target::PrefRow(_) | Target::PrefStep { .. } | Target::PrefClose | Target::PrefArea | Target::PrefBackdrop) => {}
            Some(Target::PrefCategory(_) | Target::ShortcutRow(_) | Target::ShortcutFilter) => {}
            Some(target) => debug_assert!(target.is_debug() || target.is_git() || target.is_agent() || target.is_form(), "a click on {target:?} does nothing"),
        }
    }

    /// A click on something beside or between the lines of the text.
    fn click_mark(&mut self, target: Option<Target>, position: Point) {
        match target {
            Some(Target::Gutter(line)) => self.click_gutter(line),
            Some(Target::GutterRun(index)) => self.run_entry(index),
            Some(Target::ChangeMark(line)) => self.open_change_menu(position, line),
            Some(Target::Fold(line)) => self.click_fold(line),
            Some(Target::Lens(offset)) => self.activate_lens(offset),
            Some(Target::Conflict { index, keep }) => self.click_conflict(index, keep),
            Some(Target::ConflictQuestion(index)) => {
                let done = self.ask_about_conflict(index);
                self.status_of(done);
            }
            _ => {}
        }
    }

    fn click_outline(&mut self, target: Option<Target>) {
        match target {
            Some(Target::Pinned(index)) => self.click_pinned(index),
            Some(Target::Crumb(index)) => self.open_crumb(index),
            _ => {}
        }
    }

    fn click_fold(&mut self, line: usize) {
        self.focus = Focus::Editor;
        self.edit(EditorAction::ToggleFold(Some(line)));
    }

    fn click_conflict(&mut self, index: usize, keep: aide_vcs::Keep) {
        let done = self.resolve_conflict(index, keep);
        self.status_of(done);
    }

    /// A press in the merge view.
    fn click_merge(&mut self, target: Option<Target>) {
        self.focus = Focus::Editor;
        let done = match target {
            Some(Target::MergeTake { chunk, side }) => self.toggle_merge(chunk, side),
            Some(Target::MergeNeither(chunk)) => self.take_merge(chunk, aide_vcs::Taken::Base),
            _ => Ok(()),
        };
        self.status_of(done);
    }

    /// A press in the tab row.
    fn click_tab(&mut self, target: Option<Target>, clicks: u8) {
        match target {
            Some(Target::CompareTab) => self.show_compare(),
            Some(Target::ProfileTab) => self.focus_profile(),
            Some(Target::Tab(index)) => {
                self.activate_tab(index);

                if clicks >= 2 {
                    self.editors.keep_tab(index);
                }

                self.input.dragging = Some(Target::Tab(index));
            }
            Some(Target::TabPin(index)) => {
                self.toggle_pin(index);
            }
            Some(Target::TabClose(index)) => self.ask_close_tab(index),
            _ => {}
        }
    }

    /// A press in the Terminal tool window, or on the screen of a program.
    fn click_shell(&mut self, target: Option<Target>, down: &MouseDown) {
        match target {
            Some(Target::TermTab(tab)) => self.select_shell_tab(tab),
            Some(Target::TermTabClose(index)) => self.close_shell_tab(index),
            Some(Target::TermArea(place)) => {
                self.focus = Focus::Panel(place.window().into());
                self.press_terminal(place, down.position, down.clicks);
            }
            _ => {}
        }
    }

    /// A press on a part of a find prompt.
    fn click_search(&mut self, target: Option<Target>) {
        match target {
            Some(Target::SearchOption(option)) => {
                self.search.toggle(option);
                self.preview_find();
            }
            Some(Target::ReplaceButton { all }) => self.replace_from_prompt(all),
            target => {
                self.search.editing_mask = target == Some(Target::SearchField { mask: true });
                self.search.editing_replacement = target == Some(Target::SearchReplacement);
            }
        }
    }

    /// The edge of a tool window is dragged to resize it; a double click
    /// on the bottom one maximizes the tool window.
    fn click_splitter(&mut self, side: DockSide, clicks: u8) {
        match (side, clicks >= 2) {
            (DockSide::Bottom, true) => self.run_bound("window.maximize_bottom"),
            _ => self.input.dragging = Some(Target::Splitter(side)),
        }
    }

    /// The right button opens the context menu of what is under it.
    fn right_click(&mut self, target: Option<Target>, position: Point) {
        match target {
            Some(Target::TreeRow(path)) => self.open_tree_menu(position, Some(path)),
            Some(Target::TreeArea) => self.open_tree_menu(position, None),
            Some(Target::Tab(index) | Target::TabClose(index) | Target::TabPin(index)) => self.open_tab_menu(position, index),
            Some(Target::DebugLine(line) | Target::DebugArrow(line)) => self.open_debug_menu(position, Some(line)),
            Some(Target::DebugFrame(_)) => self.open_debug_menu(position, None),
            Some(Target::GitRow(index) | Target::GitArrow(index) | Target::GitCheck(index)) => self.open_git_menu(position, index),
            Some(Target::GitCommitRow(index) | Target::GitPlanStep(index)) => self.open_commit_menu(position, index),
            Some(Target::GitHubRow(index)) => self.open_github_menu(position, index),
            Some(Target::ChangeMark(line)) => self.open_change_menu(position, line),
            Some(Target::Gutter(line)) => self.open_breakpoint_menu(position, line + 1),
            Some(Target::EditorText) => self.open_editor_menu(position),
            Some(Target::MarkdownView | Target::MarkdownLink(_)) => self.open_markdown_menu(position),
            Some(Target::TestRow(index) | Target::TestAgain(index)) => self.open_test_menu(position, index),
            Some(Target::PanelRow { window, index }) => self.open_panel_menu(position, (window, Some(index))),
            Some(Target::PanelArea(window)) => self.open_panel_menu(position, (window, None)),
            Some(Target::AgentMember(number)) => {
                let done = self.switch_agent(number);
                self.status_of(done);

                if self.agent.home.is_some() {
                    self.open_worktree_menu(position);
                }
            }
            Some(Target::AgentArea) if self.agent.term.session.is_some() => self.open_terminal_menu(position, TermPlace::Agent),
            Some(Target::TermArea(place)) => self.open_terminal_menu(position, place),
            _ => {}
        }
    }

    fn run_entry(&mut self, index: usize) {
        let path = self.editors.active_document().and_then(|document| document.path.clone());
        let config = path.zip(self.entries.items.get(index)).and_then(|(path, entry)| self.config_for_entry(&path, entry));

        match config {
            Some(config) => self.start_config(config),
            None => self.set_status(self.no_config("No run configuration fits this entry point")),
        }
    }

    pub(crate) fn activate_tab(&mut self, index: usize) {
        self.editors.activate(index);
        self.focus = Focus::Editor;
    }

    /// A click opens a folder, or shows a file as a preview; the tree
    /// keeps the keyboard, so its Copy and Paste act on the file. Two
    /// open the file for good.
    pub(crate) fn click_tree(&mut self, path: &str, clicks: u8) {
        let done = match self.is_folder(path) || clicks >= 2 {
            true => crate::commands::activate_tree_path(self, path).map_err(|error| error.to_string()),
            false => self.preview_file(path).map(|_| ()).map_err(|error| error.to_string()),
        };
        self.status_of(done);

        if clicks == 1 {
            self.focus = Focus::Tree;
        }
    }

    fn click_popup_row(&mut self, index: usize) {
        if let Some(popup) = &mut self.popup {
            popup.selected = index;
        }

        self.choose_popup_item();
    }

    fn click_editor(&mut self, down: &MouseDown) {
        let Some(offset) = self.editor_offset_at(down.position) else {
            return;
        };
        self.focus = Focus::Editor;
        self.editors.previews.selection = None;
        self.input.dragging = Some(Target::EditorText);
        let add_caret = down.modifiers.alt && down.modifiers.shift;
        // Dragging with Alt selects a rectangle.
        self.input.corner = self.editor_corner_at(down.position).filter(|_| down.modifiers.alt && !down.modifiers.shift);
        let go_to = down.modifiers.ctrl && !down.modifiers.shift && down.clicks == 1;
        let action = match (down.clicks, add_caret) {
            (_, true) => EditorAction::AddCursor { offset },
            (2, _) => EditorAction::SelectWordAt(offset),
            (3, _) => EditorAction::SelectLineAt(offset),
            _ => EditorAction::SetCursor { offset, extend: down.modifiers.shift },
        };
        // Selected text can be dragged; a click on it waits for the release.
        if down.clicks == 1 && down.modifiers == Modifiers::NONE && self.press_selection(down.position) {
            self.input.dragging = None;
            return;
        }

        self.edit(action);

        if go_to {
            self.input.dragging = None;
            self.go_to_definition();
        }
    }

    fn click_gutter(&mut self, line: usize) {
        self.focus = Focus::Editor;

        if let Some(path) = self.editors.active_document().and_then(|document| document.path.clone()) {
            self.toggle_breakpoint(&path, line + 1);
        }
    }

    /// Repaints only when the move changes something: a drag in progress
    /// or another widget under the mouse.
    fn on_mouse_move(&mut self, position: Point) {
        self.input.pointer = Some(position);

        if self.drag_field(position) {
            return;
        }

        if self.drag_carry(position) {
            return self.request_redraw();
        }

        match self.input.dragging.clone() {
            Some(Target::EditorText) => self.drag_selection(position),
            Some(Target::MarkdownView) => self.drag_markdown(position),
            Some(Target::Scrollbar) => self.drag_scrollbar(position),
            Some(Target::Minimap) => self.drag_minimap(position),
            Some(Target::Tab(index)) => self.drag_tab(index, position),
            Some(Target::AgentArea) => self.drag_terminal(TermPlace::Agent, position),
            Some(Target::TermArea(place)) => self.drag_terminal(place, position),
            Some(Target::PanelRow { window, .. }) => self.drag_panel_rows(&window, position),
            Some(Target::Splitter(side)) => self.drag_splitter(side, position),
            Some(Target::DebugSplitter) => self.drag_debug_splitter(position.x),
            Some(Target::GitSplitter) => self.drag_git_splitter(position.x),
            Some(Target::TestSplitter) => self.drag_test_splitter(position.x),
            Some(Target::ModalTitle(modal)) => self.drag_modal(modal, position),
            _ => {
                self.debug_hover_at(position);
                self.hover_at();

                // Both are looked at: neither may keep what it showed.
                if self.refresh_hot() | self.refresh_link() {
                    self.request_redraw();
                }

                return;
            }
        }

        self.request_redraw();
    }

    /// Selects rows of a tool window up to the one under the mouse.
    fn drag_panel_rows(&mut self, window: &str, position: Point) {
        if let Some(Target::PanelRow { window: over, index }) = self.target_at(position) {
            if over == window && self.panels.get(window).and_then(|state| state.selected) != Some(index) {
                self.extend_panel_selection(window, index);
            }
        }
    }

    /// Finds the widget under the mouse again; true when it changed.
    pub(crate) fn refresh_hot(&mut self) -> bool {
        let under = self.input.pointer.and_then(|position| self.target_at(position));
        self.input.over_text = under.as_ref().is_some_and(Target::is_text);
        let hot = under.filter(Target::highlights);
        let changed = hot != self.input.hot;
        self.input.hot = hot;

        if changed {
            self.tooltip_restart();
        }

        changed
    }

    /// The mouse button went up: nothing is dragged or pressed any more.
    fn release_mouse(&mut self) {
        self.input.dragging = None;
        self.input.field = None;
        self.input.pressed = None;
        self.modals.end_drag();
        self.release_markdown();
    }

    /// The shape of the mouse pointer: arrows over an edge that is, or
    /// can be, dragged to resize what it borders.
    pub(crate) fn pointer_shape(&self) -> aide_gfx::Pointer {
        use aide_gfx::Pointer;

        match self.input.dragging.as_ref().or(self.input.hot.as_ref()) {
            _ if (self.input.link.name.is_some() || self.input.link.term.is_some()) && self.input.dragging.is_none() => Pointer::Hand,
            Some(Target::Splitter(DockSide::Bottom)) => Pointer::ResizeRows,
            Some(Target::Splitter(_) | Target::DebugSplitter | Target::GitSplitter | Target::TestSplitter) => Pointer::ResizeColumns,
            None if self.input.over_text => Pointer::Text,
            Some(Target::EditorText | Target::MarkdownView) => Pointer::Text,
            Some(Target::MarkdownLink(_)) => Pointer::Hand,
            _ => Pointer::Arrow,
        }
    }

    fn drag_splitter(&mut self, side: DockSide, position: Point) {
        let dock = self.geometry.dock;
        let size = match side {
            DockSide::Left => position.x - dock.left_stripe.right(),
            DockSide::Right => dock.right_stripe.x - position.x,
            DockSide::Bottom => dock.status_bar.y - position.y,
        };
        self.dock.resize(side, size);
    }

    fn on_scroll(&mut self, position: Point, dy: f32) {
        let delta = dy.round() as isize;
        let target = self.target_at(position);

        match target {
            Some(Target::TreeRow(_) | Target::TreeArea) => self.tree.scroll = (self.tree.scroll as isize + delta).max(0) as usize,
            Some(Target::PopupRow(_) | Target::PopupArea) => {
                if let Some(popup) = &mut self.popup {
                    popup.move_selection(delta);
                }
            }
            Some(Target::PanelRow { window, .. } | Target::PanelArea(window) | Target::PanelTab(window)) => self.scroll_panel(&window, delta),
            Some(Target::DebugFrame(_) | Target::DebugThread | Target::DebugPane(crate::debug::DebugPane::Frames)) => {
                self.scroll_debug(crate::debug::DebugPane::Frames, delta)
            }
            Some(Target::DebugPane(pane)) => self.scroll_debug(pane, delta),
            Some(target) if target.is_debug() => self.scroll_debug(crate::debug::DebugPane::Tree, delta),
            Some(Target::TermArea(place)) => {
                self.scroll_term(place, delta);
            }
            Some(target) if target.is_git() => self.scroll_git_at(&target, delta),
            Some(target) if target.is_tests() => self.scroll_tests(delta),
            Some(target) if target.is_agent() => self.scroll_agent(delta),
            Some(Target::ShortcutRow(_) | Target::ShortcutFilter | Target::PrefArea | Target::PrefRow(_)) => self.scroll_shortcuts(delta),
            Some(Target::OtherPane) => {
                if let Some((document, view)) = self.editors.split.and_then(|split| self.editors.pair_mut(split.other)) {
                    view.scroll_by(delta, document.rope());
                }
            }
            Some(Target::ComparePage) => self.scroll_compare(delta),
            Some(Target::ProfilePage | Target::ProfileFrame(_) | Target::ProfileRow(_)) => self.scroll_profile(delta),
            Some(Target::PictureArea) => self.pan_picture(0, delta),
            Some(Target::MergePage | Target::MergeTake { .. } | Target::MergeNeither(_)) => self.scroll_merge(delta),
            Some(Target::MarkdownView | Target::MarkdownLink(_)) => self.scroll_markdown(delta as f32 * 20.0),
            _ => {
                if let Some((document, view)) = self.editors.active_pair_mut() {
                    view.scroll_by(delta, document.rope());
                }
            }
        }
    }

    /// Line and cell under a window position in the active editor.
    fn editor_cell_at(&self, position: Point) -> Option<Corner> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let text = self.geometry.editor_text;
        let row = ((position.y - text.y) / self.metrics.line).floor().max(0.0) as isize;
        let RowAt { line, row } = view.walk(document.rope(), view.top(), row);
        let x = ((position.x - text.x) / self.metrics.cell).round().max(0.0) as usize + view.scroll_column;
        let cell = view.rows_of(document.rope(), line).cell_at(row, x);
        Some(Corner { line, cell })
    }

    /// The corner of a rectangle of text at a window position: its cell
    /// counts the text alone, without the hints shown in the line.
    pub(crate) fn editor_corner_at(&self, position: Point) -> Option<Corner> {
        let document = self.editors.active_document()?;
        let Corner { line, cell } = self.editor_cell_at(position)?;
        let (start, text) = (document.rope().line_start(line), document.rope().line_text(line));
        let tab_width = document.settings.indent_width.max(1);
        let hinted = HintedLine { text: &text, start, hints: self.line_hints(line), tab_width };
        let (chars, width) = (text.chars().count(), aide_editor::visual_column(&text, usize::MAX, tab_width));
        let hints = hinted.cell(chars) - width;
        let inside = cell < width + hints;
        let cell = if inside { aide_editor::visual_column(&text, hinted.column(cell), tab_width) } else { cell - hints };
        Some(Corner { line, cell })
    }

    /// Buffer offset under a window position in the active editor.
    pub(crate) fn editor_offset_at(&self, position: Point) -> Option<usize> {
        let document = self.editors.active_document()?;
        let rope = document.rope();
        let Corner { line, cell } = self.editor_cell_at(position)?;
        let (start, text) = (rope.line_start(line), rope.line_text(line));
        let hinted = HintedLine { text: &text, start, hints: self.line_hints(line), tab_width: document.settings.indent_width.max(1) };
        Some(start + hinted.column(cell))
    }
}
