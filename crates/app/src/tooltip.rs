//! Tooltips: a short explanation shown when the mouse rests on a button,
//! tab, row or other control.

use crate::ide::Ide;
use crate::prefs::Pref;
use crate::target::Target;
use std::time::Duration;

/// How long the mouse must rest on a control before its tooltip shows.
pub const DELAY_MS: u64 = 500;
/// `hot_since` value that keeps the tooltip away until the mouse moves on.
const NEVER: u64 = u64::MAX;

/// What a part of the Git tool window is for.
fn git_tip(target: &Target) -> Option<String> {
    match target {
        Target::GitCheck(_) => Some("Stage for the next commit, or take out of it".to_string()),
        Target::GitStageChange(_) => Some("Put only this change into the next commit, or take it out".to_string()),
        Target::GitRollbackChange(_) => Some("Give these lines the text of the last commit".to_string()),
        Target::AgentKeepChange(_) => Some("Take this change off the list; the file stays as it is".to_string()),
        Target::AgentUndoChange(_) => Some("Give these lines the text from before the agent".to_string()),
        Target::GitMessage => Some("The message of the next commit\nEnter commits what is staged, or every changed tracked file when nothing is".to_string()),
        Target::GitRow(_) => Some("Double-click opens the file\nRight-click for more actions".to_string()),
        Target::GitHubRow(_) => Some("Double-click opens its page on GitHub\nRight-click for more actions".to_string()),
        _ => None,
    }
}

/// The name and the key of an option of the find prompts.
fn option_tip(option: crate::search_form::SearchOption) -> String {
    let (_, name, key) = option.describe();
    format!("{name} (Alt+{})", key.to_ascii_uppercase())
}

/// What a button beside a merge conflict does.
fn conflict_tip(target: &Target) -> &'static str {
    match target {
        Target::Conflict { keep: aide_vcs::Keep::Current, .. } => "Keep the version of the branch that is merged into",
        Target::Conflict { keep: aide_vcs::Keep::Incoming, .. } => "Keep the version that comes in with the merge",
        Target::Conflict { keep: aide_vcs::Keep::Both, .. } => "Keep both versions, the current one first",
        _ => "Write a question about this conflict for the agent\nYou send it",
    }
}

impl Ide {
    /// Name and shortcut of a command, then what it does.
    pub(crate) fn command_tip(&self, command: &str) -> Option<String> {
        let tool = self.registry.get(command)?;
        let title = tool.title.clone().unwrap_or_else(|| tool.name.clone());
        let heading = match self.shown_keys(command) {
            Some(keys) => format!("{title} ({keys})"),
            None => title.clone(),
        };

        // A description that only repeats the title adds nothing.
        match tool.description.starts_with(title.as_str()) {
            true => Some(heading),
            false => Some(format!("{heading}\n{}", tool.description)),
        }
    }

    fn tab_tip(&self, index: usize) -> Option<String> {
        self.editors.document(index).map(|document| document.path.clone().unwrap_or_else(|| "A buffer that has no file yet".to_string()))
    }

    /// What the control under the mouse is for; `None` for controls that
    /// already say everything (list rows, text).
    pub fn tooltip_text(&self, target: &Target) -> Option<String> {
        match target {
            Target::Command(command) => self.command_tip(command),
            Target::OpenProject(folder) => Some(self.recent_project_tip(folder)),
            target if target.is_git() => git_tip(target),
            Target::Stripe(id) => Some(format!("{} tool window\nClick to show or hide it", Ide::panel_title(id))),
            Target::PanelTab(id) => Some(format!("Show the {} tool window", Ide::panel_title(id))),
            Target::Tab(index) => self.titled_tab_tip(*index),
            Target::TermTab(_) => Some("Show this terminal".to_string()),
            Target::TermTabClose(_) => Some("Close the terminal and stop what runs in it".to_string()),
            Target::TabPin(_) => Some("Unpin the tab".to_string()),
            Target::TabClose(_) => self.command_tip("file.close"),
            Target::TreeRow(path) => Some(format!("{path}\nRight-click for more actions")),
            Target::GutterRun(_) => Some("Run this function\nUses the Run tool window; Debug starts it under the debugger".to_string()),
            Target::ChangeMark(_) => Some("Changed since the last commit\nClick to see what stood here, to roll it back or to stage it".to_string()),
            Target::CallArrow(_) => Some("Open or close this level\nRight and Left do so with the keyboard".to_string()),
            Target::Fold(_) => self.command_tip("editor.toggle_fold"),
            Target::Pinned(_) => Some("Go to this line".to_string()),
            Target::Crumb(_) => Some("List what is here, to go to it".to_string()),
            Target::MarkdownLink(index) => self.editors.previews.laid.as_ref().and_then(|laid| laid.links.get(*index)).cloned(),
            Target::Lens(_) => Some("List the usages of this function in the Usages tool window".to_string()),
            Target::MenuRow(index) => self.menu.as_ref().and_then(|menu| menu.items.get(*index)).and_then(|item| self.command_tip(item.command()?)),
            Target::SearchOption(option) => Some(option_tip(*option)),
            Target::PrefRow(row) => Pref::ALL.get(*row).map(|pref| format!("{}\nClick to change", pref.describe().2)),
            Target::PrefStep { forward, .. } => Some(if *forward { "Next value" } else { "Previous value" }.to_string()),
            Target::ShortcutRow(_) => {
                Some("Click, then press the new shortcut\nEscape cancels, Backspace removes it, Delete restores the preset's".to_string())
            }
            Target::FormOption(index) => {
                self.modals.form.as_ref().and_then(|form| form.offered().get(*index).map(|option| option.detail.clone())).filter(|detail| !detail.is_empty())
            }
            Target::FormClose => Some("Close (Escape)".to_string()),
            Target::FormField(index) => {
                self.modals.form.as_ref().and_then(|form| form.fields.get(*index)).map(|field| field.hint.clone()).filter(|hint| !hint.is_empty())
            }
            Target::FormStep { forward, .. } => Some(if *forward { "Next value" } else { "Previous value" }.to_string()),
            Target::PrefClose => Some("Close (Escape)".to_string()),
            Target::PrefCategory(_) => Some("Show the settings of this category".to_string()),
            Target::MemoryMeter => Some("Memory used by AIDE right now".to_string()),
            Target::Conflict { .. } | Target::ConflictQuestion(_) => Some(conflict_tip(target).to_string()),
            Target::CompareTab => self.compared_titles(),
            Target::ProfileTab => self.command_tip("profile.focus"),
            Target::ProfileFrame(node) => self.profile_tip(*node),
            target if target.is_agent() => self.agent_tip(target),
            target if target.is_tests() => self.test_tip(target),
            _ => self.debug_tip(target),
        }
    }

    fn agent_tip(&self, target: &Target) -> Option<String> {
        match target {
            Target::AgentTab => self.command_tip("agent.focus").map(|tip| format!("{tip}\nThe conversation with the coding agent, over the whole editor area")),
            Target::AgentMember(number) => self.member_tip(*number),
            Target::AgentWorktree => Some("Merge, open or remove the worktree of this agent".to_string()),
            Target::AgentChoice(index) => {
                self.agent_choices().get(*index).map(|choice| format!("Work with {}\nRuns: {}", choice.name, choice.command.join(" ")))
            }
            _ => None,
        }
    }

    fn titled_tab_tip(&self, index: usize) -> Option<String> {
        let preview = self.editors.tabs.get(index).is_some_and(|tab| tab.preview);
        let note = if preview { "A preview: the next file you click takes its place, a double click keeps it" } else { "Right-click for more actions" };
        self.tab_tip(index).map(|path| format!("{path}\n{note}"))
    }

    /// What the controls of the Debug tool window are for.
    fn debug_tip(&self, target: &Target) -> Option<String> {
        match target {
            Target::DebugFrame(index) => self.debug.frames.get(*index).map(|frame| match &frame.path {
                Some(path) => format!("{}\n{path}:{}", frame.name, frame.line),
                None => format!("{}\nNo source for this frame", frame.name),
            }),
            Target::DebugLine(line) => self.debug_tree().get(*line).map(|line| {
                let row = self.debug_row(*line);
                format!("{} = {}\nRight-click for more actions", row.variable.name, crate::util::truncate(&row.variable.value, 300))
            }),
            Target::DebugThread => Some("Choose the thread whose frames are shown".to_string()),
            _ => None,
        }
    }

    /// Called when the control under the mouse changed.
    pub(crate) fn tooltip_restart(&mut self) {
        self.input.hot_since = self.services.clock.now_ms();
        self.input.tip_shown = false;
    }

    /// A click or a key press hides the tooltip until the mouse moves to
    /// another control.
    pub(crate) fn tooltip_dismiss(&mut self) {
        self.input.hot_since = NEVER;
        self.input.tip_shown = false;
    }

    /// Milliseconds until the tooltip of the control under the mouse is
    /// due; `None` when there is nothing to wait for.
    fn tooltip_wait(&self) -> Option<u64> {
        let hot = self.input.hot.is_some() || self.modals.surface.hot.is_some();
        let waiting = hot && !self.input.tip_shown && self.input.hot_since != NEVER;
        waiting.then(|| DELAY_MS.saturating_sub(self.services.clock.now_ms().saturating_sub(self.input.hot_since)))
    }

    /// Shows the tooltip once the mouse has rested long enough.
    pub(crate) fn tooltip_tick(&mut self) {
        if self.tooltip_wait() == Some(0) {
            self.input.tip_shown = true;
            self.request_redraw();
        }
    }

    /// The tooltip to draw now.
    pub(crate) fn tooltip(&self) -> Option<String> {
        self.input.hot.as_ref().filter(|_| self.input.tip_shown).and_then(|target| self.tooltip_text(target))
    }

    /// When the event loop should wake up by itself: for a parked tool
    /// call, a tooltip that is due, or the next memory reading.
    pub fn next_wake(&self) -> Duration {
        let parked = (!self.pending.is_empty()).then_some(50);
        let tooltip = self.tooltip_wait().map(|wait| wait + 1);
        let syntax = self.syntax_wait().map(|wait| wait + 1);
        let tokens = [
            self.tokens_wait(),
            self.occurrences_wait(),
            self.lens_wait(),
            self.debug_hover_wait(),
            self.hover_wait(),
            self.overview_wait(),
            self.recovery_wait(),
            self.question_wait(),
            self.agent_changes_wait(),
            self.github_wait(),
            self.news_wait(),
        ]
        .into_iter()
        .flatten()
        .min()
        .map(|wait| wait + 1);
        let selecting = matches!(self.input.dragging, Some(Target::EditorText)).then_some(40);
        let earliest = [parked, tooltip, syntax, tokens, selecting].into_iter().flatten().fold(crate::status::MEMORY_EVERY_MS, u64::min);
        Duration::from_millis(earliest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "fn main() {}\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    #[test]
    fn controls_explain_themselves() {
        let ide = ide();
        let build = ide.tooltip_text(&Target::Command("run.build".into())).unwrap();
        assert_eq!(build, "Build Project (Ctrl+F9)", "a description repeating the title is left out");
        let close = ide.tooltip_text(&Target::TabClose(0)).unwrap();
        assert!(close.starts_with("Close Tab") && close.lines().count() == 2, "{close}");
        assert_eq!(ide.tooltip_text(&Target::Tab(0)).unwrap().lines().next(), Some("/w/a.rs"));
        assert!(ide.tooltip_text(&Target::Stripe("project".into())).unwrap().starts_with("Project tool window"));
        assert!(ide.tooltip_text(&Target::PrefRow(1)).unwrap().starts_with("Size of the code font"));
        assert_eq!(ide.tooltip_text(&Target::EditorText), None);
        assert_eq!(ide.tooltip_text(&Target::Command("no.such".into())), None);
    }

    #[test]
    fn a_tooltip_shows_after_the_mouse_rests_and_hides_on_a_click() {
        let mut ide = ide();
        ide.input.hot = Some(Target::Command("run.build".into()));
        ide.tooltip_restart();
        ide.tooltip_tick();
        assert!(ide.tooltip().is_none() && ide.next_wake() <= Duration::from_millis(DELAY_MS + 1));
        ide.input.hot_since -= DELAY_MS;
        ide.tooltip_tick();
        assert!(ide.tooltip().unwrap().starts_with("Build Project"));
        ide.tooltip_dismiss();
        ide.tooltip_tick();
        assert!(ide.tooltip().is_none());
        assert_eq!(ide.next_wake(), Duration::from_millis(crate::status::MEMORY_EVERY_MS));
    }
}
