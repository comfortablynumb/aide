//! The Agent page: the conversation with the coding agent, shown over
//! the whole editor area by the first tab of the tab row, and the choice
//! of the agent to talk to.

use crate::agent::Speaker;
use crate::agents::{self, AgentChoice, AgentRun};
use crate::ide::{Focus, Ide};
use crate::panels::PanelLine;
use crate::popup::{PopupAction, PopupItem};
use crate::tabs::DocId;
use crate::target::Target;
use aide_ui::Rect;

/// Height of the row with the agent's name and its buttons.
pub(crate) const HEADER: f32 = 34.0;
/// Lines of the message field: it grows with what is in it.
const INPUT_LINES: usize = 3;
const MOST_INPUT_LINES: usize = 14;
/// Room between the message and the edges of its field.
pub(crate) const INPUT_PADDING: f32 = 12.0;
/// The conversation is kept to a readable width on wide windows.
const MAX_COLUMNS: usize = 120;
const MARGIN: f32 = 24.0;

/// Where the parts of the page are; set when it is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AgentRects {
    pub area: Rect,
    pub header: Rect,
    /// The conversation.
    pub body: Rect,
    /// The message field.
    pub input: Rect,
    /// The terminal, when the agent's own program runs in one.
    pub term: Rect,
}

impl AgentRects {
    /// Splits `area`, with room for the `message` being typed; `line` and
    /// `cell` are the sizes of a text line and of a character.
    pub fn new(area: Rect, line: f32, cell: f32, message: &str) -> Self {
        let mut rest = area;
        let header = rest.take_top(HEADER);
        let width = (rest.w - 2.0 * MARGIN).min(MAX_COLUMNS as f32 * cell).max(cell);
        let x = rest.x + (rest.w - width) / 2.0;
        let columns = ((width - 2.0 * INPUT_PADDING) / cell) as usize;
        let lines = crate::text_field::wrapped_rows(message, columns).len().clamp(INPUT_LINES, MOST_INPUT_LINES);
        let input_height = (lines as f32 * line + 16.0).min(rest.h / 2.0);
        let input = Rect::new(x, rest.bottom() - input_height - 14.0, width, input_height);
        let body = Rect::new(x, rest.y + 8.0, width, (input.y - rest.y - 20.0).max(0.0));
        Self { area, header, body, input, term: crate::agent_term::terminal_rect(area, header) }
    }
}

/// What the page remembers between frames.
#[derive(Debug, Default)]
pub struct AgentPage {
    /// The page covers the editor area.
    pub shown: bool,
    pub scroll: usize,
    /// The reader scrolled up: new text does not pull the view down.
    detached: bool,
    /// Characters that fit in a row of the conversation.
    pub columns: usize,
    /// The active file tab when the page was shown; a change means a
    /// file was opened, which the page gives way to.
    seen: Option<(usize, DocId)>,
    pub rects: AgentRects,
    /// The agent waits for an answer while the page is hidden.
    pub wants_attention: bool,
}

impl Ide {
    fn active_tab_key(&self) -> Option<(usize, DocId)> {
        self.editors.active.and_then(|index| self.editors.tabs.get(index).map(|tab| (index, tab.doc)))
    }

    /// Shows the Agent page and gives it the keyboard.
    pub fn show_agent_page(&mut self) {
        self.agent.page.shown = true;
        self.agent.page.wants_attention = false;
        self.agent.page.seen = self.active_tab_key();
        self.dismiss_assist();
        self.focus = Focus::Panel("agent".into());
        self.request_redraw();
    }

    /// Returns to the files, if one is open.
    pub fn hide_agent_page(&mut self) {
        if self.editors.tabs.is_empty() {
            return;
        }

        self.agent.page.shown = false;

        if self.focus == Focus::Panel("agent".into()) {
            self.focus = Focus::Editor;
        }

        self.request_redraw();
    }

    pub fn toggle_agent_page(&mut self) {
        match self.agent.page.shown {
            true => self.hide_agent_page(),
            false => self.show_agent_page(),
        }
    }

    /// The page gives way when the keyboard went to the editor, or when
    /// a file was opened from elsewhere (the tree, a search). Files the
    /// agent opens while you talk to it do not take the page away.
    pub(crate) fn sync_agent_page(&mut self) {
        let page = &self.agent.page;

        if !page.shown {
            return;
        }

        let key = self.active_tab_key();
        let on_page = self.focus == Focus::Panel("agent".into());

        if self.focus == Focus::Editor || (key != page.seen && !on_page) {
            self.agent.page.shown = self.editors.tabs.is_empty();
        }

        self.agent.page.seen = key;
    }

    /// The agent needs an answer: marks the Agent tab unless the page is
    /// in front. The keyboard stays where it is, so that what is being
    /// typed elsewhere cannot answer the agent by accident.
    pub(crate) fn agent_wants_attention(&mut self) {
        if !self.agent.page.shown {
            self.agent.page.wants_attention = true;
            self.set_status("The agent is waiting for your answer: open the Agent tab");
        }

        self.request_redraw();
    }

    /// The rows of the conversation: what was said, a change to review,
    /// a permission to give.
    pub(crate) fn agent_page_rows(&self) -> Vec<(PanelLine, Option<usize>)> {
        let mut rows = self.agent_rows();
        // The last row is the prompt, which the page shows as a field.
        rows.pop();
        rows
    }

    /// Places the parts of the page in `area` and keeps the conversation
    /// at its end unless the reader scrolled up.
    pub(crate) fn layout_agent(&mut self, area: Rect) {
        let rects = AgentRects::new(area, self.metrics.line, self.metrics.cell, &self.agent.input);
        self.agent.page.rects = rects;
        self.agent.page.columns = ((rects.body.w / self.metrics.cell).floor() as usize).saturating_sub(1).max(20);
        let visible = ((rects.body.h / self.metrics.line).floor() as usize).max(1);
        let end = self.agent_page_rows().len().saturating_sub(visible);
        let page = &mut self.agent.page;

        if page.scroll >= end {
            page.detached = false;
        }

        if !page.detached {
            page.scroll = end;
        }

        self.layout_agent_terminal();
    }

    pub(crate) fn scroll_agent(&mut self, delta: isize) {
        if self.scroll_term(crate::term_session::TermPlace::Agent, delta) {
            return;
        }

        let page = &mut self.agent.page;
        page.scroll = (page.scroll as isize + delta).max(0) as usize;
        page.detached = true;
        self.request_redraw();
    }

    /// The agent of the settings files: the project's, else the user's.
    fn configured_agent(&self) -> Option<AgentRun> {
        let run = |agent: &aide_workspace::AgentSettings| agent.command.clone().map(|command| AgentRun { command, terminal: agent.terminal.unwrap_or(false) });
        run(&self.settings.project.agent).or_else(|| run(&self.settings.user.agent))
    }

    /// How the agent is started: as chosen in this window, else as the
    /// settings say.
    pub fn agent_run(&self) -> Option<AgentRun> {
        self.agent.chosen.clone().or_else(|| self.configured_agent())
    }

    /// The command that starts the agent.
    pub fn agent_command(&self) -> Option<Vec<String>> {
        self.agent_run().map(|run| run.command)
    }

    /// Name of the agent in use, or what to do when there is none.
    pub fn agent_name(&self) -> String {
        self.agent_command().map_or_else(|| "Choose an agent".to_string(), |command| agents::name_of(&command))
    }

    /// The agents that can be started here: the known ones found on this
    /// computer, in a terminal and then through the protocol, then the
    /// one the settings name if it is another.
    pub fn agent_choices(&self) -> Vec<AgentChoice> {
        let processes = self.services.processes.clone();
        let installed = |program: &str| processes.find_program(program).is_some();
        let mut choices = agents::detect_terminal(&installed);
        choices.extend(agents::detect(&installed));

        if let Some(run) = self.configured_agent().filter(|run| choices.iter().all(|choice| choice.run() != *run)) {
            let name = agents::name_of(&run.command);
            let note = format!("from settings.toml: {}", run.command.join(" "));
            choices.push(AgentChoice { id: "settings".into(), name, note, command: run.command, terminal: run.terminal });
        }

        choices
    }

    /// Names of the known agents that are not installed.
    pub fn agents_not_found(&self) -> Vec<&'static str> {
        let processes = self.services.processes.clone();
        agents::missing(&|program| processes.find_program(program).is_some())
    }

    /// Talks to the agent `id` from now on: the running one is stopped,
    /// the choice is kept in the user settings, and the new one starts.
    pub fn select_agent(&mut self, id: &str) -> Result<(), String> {
        let choice = self.agent_choices().into_iter().find(|choice| choice.id == id).ok_or_else(|| format!("no agent `{id}` was found on this computer"))?;
        self.stop_agent();
        self.agent.chosen = Some(choice.run());

        if choice.id != "settings" {
            self.settings.user.agent.command = Some(choice.command.clone());
            self.settings.user.agent.terminal = choice.terminal.then_some(true);
            self.save_user_settings()?;
        }

        if !choice.terminal {
            self.agent.say(Speaker::Info, format!("Using {} ({})", choice.name, choice.note));
        }

        self.show_agent_page();
        self.start_agent()
    }

    /// Handles a click on the Agent tab or its page; false when `target`
    /// is something else.
    pub(crate) fn click_agent(&mut self, target: &Option<Target>) -> bool {
        match target {
            Some(Target::AgentTab | Target::AgentArea | Target::AgentInput) => self.show_agent_page(),
            Some(Target::AgentRow(index)) => {
                self.show_agent_page();
                self.activate_agent_row(*index);
            }
            Some(Target::AgentChoice(index)) => self.choose_agent_at(*index),
            Some(Target::AgentMember(number)) => {
                self.show_agent_page();
                let done = self.switch_agent(*number);
                self.status_of(done);
            }
            Some(Target::AgentWorktree) => self.open_worktree_menu(self.input.pointer.unwrap_or_default()),
            _ => return false,
        }

        true
    }

    /// A click on the `index`-th agent offered on the page.
    pub(crate) fn choose_agent_at(&mut self, index: usize) {
        let Some(choice) = self.agent_choices().into_iter().nth(index) else {
            return;
        };

        if let Err(error) = self.select_agent(&choice.id) {
            self.agent.say(Speaker::Error, error);
        }
    }

    /// Stops the agent and starts it again with an empty conversation.
    pub fn restart_agent(&mut self) -> Result<(), String> {
        self.stop_agent();
        self.agent.transcript.clear();
        self.agent.page.scroll = 0;
        self.start_agent()
    }

    /// The rows of the "Choose Agent" list.
    pub(crate) fn agent_items(&self, query: &str) -> Vec<PopupItem> {
        let wanted = query.to_lowercase();
        let current = self.agent_run();
        let item = |choice: AgentChoice| PopupItem {
            label: if current == Some(choice.run()) { format!("{} (in use)", choice.title()) } else { choice.title() },
            detail: choice.note.clone(),
            action: PopupAction::Agent(choice.id),
        };
        self.agent_choices().into_iter().filter(|choice| choice.title().to_lowercase().contains(&wanted)).map(item).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    fn ide(host: MockProcessHost) -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.rs", "fn a() {}\n").with_file("/w/b.rs", "fn b() {}\n");
        let mut ide = Ide::new(test_services_with(fs, host));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    fn with_agents() -> Ide {
        ide(MockProcessHost::new().installed("claude").installed("npx").installed("opencode").on("/usr/bin/opencode", MockRun::ok("")))
    }

    #[test]
    fn installed_agents_are_offered_and_the_chosen_one_is_started_and_remembered() {
        let mut ide = with_agents();
        let names: Vec<String> = ide.agent_choices().into_iter().map(|choice| choice.title()).collect();
        assert_eq!(names, ["Claude \u{2014} terminal", "OpenCode \u{2014} terminal", "Claude \u{2014} ACP", "OpenCode \u{2014} ACP"]);
        assert!(ide.agents_not_found().contains(&"Gemini CLI") && !ide.agents_not_found().contains(&"Claude"));
        assert_eq!(ide.agent_name(), "Choose an agent");
        ide.select_agent("opencode").unwrap();
        assert!(ide.agent.is_running() && ide.agent.page.shown);
        assert_eq!((ide.agent_name().as_str(), ide.agent_command().unwrap().join(" ").as_str()), ("OpenCode", "opencode acp"));
        let saved = ide.services.fs.read_to_string("/user/settings.toml").unwrap();
        assert!(saved.contains("opencode") && saved.contains("acp"));
        let labels: Vec<String> = ide.agent_items("open").into_iter().map(|item| item.label).collect();
        assert_eq!(labels, ["OpenCode \u{2014} terminal", "OpenCode \u{2014} ACP (in use)"]);
        assert!(ide.select_agent("gemini").is_err());
    }

    #[test]
    fn the_agent_of_the_settings_is_one_of_the_choices() {
        let fs = MemoryFs::new().with_file("/w/.aide/settings.toml", "[agent]\ncommand = [\"python\", \"agent.py\"]\n");
        let mut ide = Ide::new(test_services_with(fs, MockProcessHost::new().installed("opencode")));
        ide.open_folder("/w").unwrap();
        let choices = ide.agent_choices();
        assert_eq!((choices[2].id.as_str(), choices[2].name.as_str(), choices[2].terminal), ("settings", "python", false));
        assert_eq!(ide.agent_name(), "python");
    }

    #[test]
    fn the_page_gives_way_to_files_but_not_to_what_the_agent_opens() {
        let mut ide = with_agents();
        ide.show_agent_page();
        ide.sync_agent_page();
        assert!(ide.agent.page.shown && ide.focus == Focus::Panel("agent".into()));
        ide.open_file("/w/b.rs").unwrap();
        ide.focus = Focus::Panel("agent".into());
        ide.sync_agent_page();
        assert!(ide.agent.page.shown, "a file opened while the page has the keyboard stays behind it");
        ide.activate_tab(0);
        ide.sync_agent_page();
        assert!(!ide.agent.page.shown);
        ide.show_agent_page();
        ide.focus = Focus::Tree;
        ide.editors.activate(1);
        ide.sync_agent_page();
        assert!(!ide.agent.page.shown, "a file opened from the tree is shown");
    }

    #[test]
    fn a_popup_closed_on_the_page_returns_to_it_and_a_chosen_file_leaves_it() {
        let mut ide = with_agents();
        ide.show_agent_page();
        crate::commands::open_popup(&mut ide, crate::popup::PopupMode::Agents);
        ide.close_popup();
        ide.sync_agent_page();
        assert!(ide.agent.page.shown && ide.focus == Focus::Panel("agent".into()));
        crate::commands::open_popup(&mut ide, crate::popup::PopupMode::Files);
        ide.popup.as_mut().unwrap().items = vec![PopupItem { label: "b.rs".into(), detail: String::new(), action: PopupAction::OpenFile("/w/b.rs".into()) }];
        ide.choose_popup_item();
        ide.sync_agent_page();
        assert!(!ide.agent.page.shown && ide.focus == Focus::Editor);
    }

    #[test]
    fn the_message_field_grows_with_the_message() {
        let height = |message: &str| AgentRects::new(Rect::new(0.0, 0.0, 800.0, 900.0), 20.0, 8.0, message).input.h;
        assert_eq!((height(""), height("a\nb\nc")), (76.0, 76.0));
        assert_eq!(height("a\nb\nc\nd\ne"), 116.0);
        assert_eq!(height(&"a\n".repeat(100)), 296.0, "but leaves room for the conversation");
    }

    #[test]
    fn a_request_marks_the_tab_instead_of_taking_the_keyboard() {
        let mut ide = with_agents();
        ide.agent_wants_attention();
        assert!(ide.agent.page.wants_attention && ide.focus == Focus::Editor);
        ide.show_agent_page();
        assert!(!ide.agent.page.wants_attention);
        ide.hide_agent_page();
        assert!(!ide.agent.page.shown && ide.focus == Focus::Editor);
    }

    #[test]
    fn the_conversation_follows_its_end_until_the_reader_scrolls_up() {
        let mut ide = with_agents();
        (0..80).for_each(|index| ide.agent.say(Speaker::Agent, format!("line {index}")));
        ide.layout_agent(Rect::new(0.0, 0.0, 900.0, 500.0));
        let end = ide.agent.page.scroll;
        assert!(end > 0 && ide.agent.page.columns >= 20);
        ide.scroll_agent(-5);
        ide.agent.say(Speaker::Agent, "more");
        ide.layout_agent(Rect::new(0.0, 0.0, 900.0, 500.0));
        assert_eq!(ide.agent.page.scroll, end - 5);
        ide.scroll_agent(500);
        ide.layout_agent(Rect::new(0.0, 0.0, 900.0, 500.0));
        assert_eq!(ide.agent.page.scroll, end + 1, "back at the end, it follows again");
    }
}
