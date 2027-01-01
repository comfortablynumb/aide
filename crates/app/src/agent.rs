//! The agent session: hosts an external coding agent over the Agent
//! Client Protocol and keeps the conversation (shown by `agent_page`).

use crate::fields::FieldId;
use crate::ide::{Focus, Ide};
use crate::news::AgentNews;
use crate::panels::{PanelLine, Tone};
use crate::text_field::{FieldKey, TextField};
use aide_acp::{AcpEvent, AcpOutbox, AgentClient, McpServerSpec, PermissionOption};
use aide_process::{CommandSpec, Framing, JsonStream, StreamEvent};
use aide_text::Edit;
use aide_ui::{Key, KeyPress};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const MAX_ENTRIES: usize = 2000;
const WRAP_COLUMNS: usize = 110;
const STDERR_TAIL: usize = 6;

struct StreamOutbox(Arc<JsonStream>);

impl AcpOutbox for StreamOutbox {
    fn send(&self, message: Value) {
        self.0.send(message);
    }
}

struct Active {
    client: AgentClient,
    stream: Arc<JsonStream>,
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    User,
    Agent,
    Thought,
    Tool,
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub speaker: Speaker,
    pub text: String,
    /// Tool call this entry tracks, so status updates replace it.
    pub tool: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingPermission {
    request: Value,
    pub title: String,
    pub options: Vec<PermissionOption>,
}

pub struct AgentState {
    active: Option<Active>,
    pub transcript: Vec<Entry>,
    /// The prompt being typed.
    pub input: TextField,
    /// The question AIDE wrote there last; unchanged, the next one
    /// replaces it.
    pub(crate) asked: String,
    pub permission: Option<PendingPermission>,
    /// File changes the agent asked for, waiting to be accepted.
    pub reviews: std::collections::VecDeque<crate::agent_review::PendingWrite>,
    /// Last lines the agent wrote to its standard error.
    stderr: Vec<String>,
    /// A prompt sent before the agent was ready.
    queued: Option<String>,
    /// Counts finished turns and failures; tools wait for it to change.
    pub turns: u64,
    /// The IDE's own MCP server, offered to the agent.
    pub mcp_bridge: Option<McpServerSpec>,
    /// The Agent page of the editor area.
    pub page: crate::agent_page::AgentPage,
    /// The agent chosen in this window; it wins over the settings.
    pub chosen: Option<crate::agents::AgentRun>,
    /// The agent's own program in a terminal, instead of a conversation.
    pub term: crate::agent_term::TermState,
    /// What the agent changed since it was looked at last.
    pub changes: crate::agent_changes::AgentChanges,
    /// Tells the agents of the window apart; 0 is the first one.
    pub number: usize,
    /// The worktree it works in, instead of the project folder.
    pub home: Option<crate::worktrees::Home>,
    generation: u64,
    inbox: Receiver<(u64, StreamEvent)>,
    outbox: Arc<Mutex<Sender<(u64, StreamEvent)>>>,
}

impl Default for AgentState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            active: None,
            transcript: Vec::new(),
            input: TextField::default(),
            asked: String::new(),
            permission: None,
            reviews: Default::default(),
            stderr: Vec::new(),
            queued: None,
            turns: 0,
            mcp_bridge: None,
            page: Default::default(),
            chosen: None,
            term: Default::default(),
            changes: Default::default(),
            number: 0,
            home: None,
            generation: 0,
            inbox,
            outbox: Arc::new(Mutex::new(outbox)),
        }
    }
}

impl AgentState {
    pub fn is_running(&self) -> bool {
        self.active.is_some() || self.term.is_running()
    }

    pub fn is_ready(&self) -> bool {
        self.active.as_ref().is_some_and(|active| active.client.is_ready())
    }

    /// True while a prompt is being worked on or waits for the agent to start.
    pub fn is_busy(&self) -> bool {
        self.queued.is_some() || self.active.as_ref().is_some_and(|active| active.client.is_busy())
    }

    pub(crate) fn say(&mut self, speaker: Speaker, text: impl Into<String>) {
        self.transcript.push(Entry { speaker, text: text.into(), tool: None });
        let excess = self.transcript.len().saturating_sub(MAX_ENTRIES);
        self.transcript.drain(..excess);
    }

    /// Appends streamed text to the last entry of the same speaker.
    fn stream(&mut self, speaker: Speaker, text: &str) {
        match self.transcript.last_mut().filter(|entry| entry.speaker == speaker) {
            Some(entry) => entry.text.push_str(text),
            None => self.say(speaker, text),
        }
    }

    fn tool(&mut self, id: String, title: &str, status: &str) {
        let existing = self.transcript.iter_mut().rev().find(|entry| entry.tool.as_deref() == Some(id.as_str()));
        let old = existing.as_ref().map(|entry| entry.text.clone()).unwrap_or_default();
        let (old_title, old_status) = old.rsplit_once("  \u{2014} ").unwrap_or((old.as_str(), ""));
        let title = if title.is_empty() { old_title } else { title };
        let status = if status.is_empty() { old_status } else { status };
        let text = format!("{title}  \u{2014} {status}");

        match existing {
            Some(entry) => entry.text = text,
            None => self.transcript.push(Entry { speaker: Speaker::Tool, text, tool: Some(id) }),
        }
    }
}

/// Takes the first `width` characters off a row that is too long for
/// one line and returns them.
fn cut_front(row: &mut String, width: usize) -> String {
    let at = row.char_indices().nth(width.max(1)).map_or(row.len(), |(at, _)| at);
    let rest = row.split_off(at);
    std::mem::replace(row, rest)
}

/// Splits text into rows of at most `width` characters, at spaces if
/// possible; a word longer than a row (a path) is cut.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();

    for line in text.lines() {
        let mut row = String::new();

        for word in line.split_inclusive(' ') {
            if !row.is_empty() && row.chars().count() + word.trim_end().chars().count() > width {
                rows.push(std::mem::take(&mut row).trim_end().to_string());
            }

            row.push_str(word);

            while row.trim_end().chars().count() > width {
                rows.push(cut_front(&mut row, width));
            }
        }

        rows.push(row.trim_end().to_string());
    }

    rows
}

fn entry_rows(entry: &Entry, columns: usize) -> Vec<PanelLine> {
    let (prefix, tone) = match entry.speaker {
        Speaker::User => ("\u{203A} ", Tone::Link),
        Speaker::Agent => ("  ", Tone::Normal),
        Speaker::Thought => ("  \u{2026} ", Tone::Dim),
        Speaker::Tool => ("  \u{2699} ", Tone::Dim),
        Speaker::Info => ("", Tone::Dim),
        Speaker::Error => ("", Tone::Error),
    };
    let rows = wrap(&entry.text, columns.saturating_sub(prefix.chars().count()).max(1));
    let indent = " ".repeat(prefix.chars().count());
    rows.into_iter()
        .enumerate()
        .map(|(index, row)| PanelLine { text: format!("{}{row}", if index == 0 { prefix } else { &indent }), tone, location: None })
        .collect()
}

impl Ide {
    /// Rows of the conversation and, for permission rows, the option each
    /// one selects; the last row is the prompt.
    pub(crate) fn agent_rows(&self) -> Vec<(PanelLine, Option<usize>)> {
        let agent = &self.agent;
        let plain = |text: String, tone: Tone| (PanelLine { text, tone, location: None }, None);
        let columns = if agent.page.columns == 0 { WRAP_COLUMNS } else { agent.page.columns };
        let mut rows: Vec<(PanelLine, Option<usize>)> = agent.transcript.iter().flat_map(|entry| entry_rows(entry, columns)).map(|line| (line, None)).collect();

        rows.extend(self.review_rows());

        if let Some(permission) = agent.permission.as_ref().filter(|_| agent.reviews.is_empty()) {
            rows.extend(wrap(&format!("Permission needed: {}", permission.title), columns).into_iter().map(|row| plain(row, Tone::Warning)));
            let option = |(index, option): (usize, &PermissionOption)| {
                (PanelLine { text: format!("  [{}] {}", index + 1, option.name), tone: Tone::Link, location: None }, Some(index))
            };
            rows.extend(permission.options.iter().enumerate().map(option));
        }

        let focused = self.focus == Focus::Panel("agent".into());
        let prompt = match (agent.input.is_empty(), focused, agent.is_busy()) {
            (true, _, true) => "The agent is working\u{2026} (Escape cancels)".to_string(),
            (true, false, false) => "Click here or press Alt+9, then type a message for the agent.".to_string(),
            (_, true, _) => format!("\u{203A} {}\u{2588}", agent.input),
            (false, false, _) => format!("\u{203A} {}", agent.input),
        };
        rows.push(plain(prompt, if agent.input.is_empty() && !focused { Tone::Dim } else { Tone::Normal }));
        rows
    }

    /// Starts the agent chosen in the Agent tab, or configured under
    /// `[agent] command` in the settings.
    pub fn start_agent(&mut self) -> Result<(), String> {
        if self.agent.is_running() {
            return Ok(());
        }

        let run = self.agent_run();
        self.watch_agent_changes();

        if let Some(run) = run.as_ref().filter(|run| run.terminal) {
            return self.start_agent_terminal(&run.command);
        }

        let command = run.map(|run| run.command);
        let Some([program, args @ ..]) = command.as_deref() else {
            return Err("no agent is chosen: pick one in the Agent tab, or set `command` under [agent] in settings.toml".to_string());
        };
        let root = self.agent_home().ok_or("open a folder before starting the agent")?;
        // The full path lets Windows start launchers such as `npx.cmd`.
        let found = self.services.processes.find_program(program).unwrap_or_else(|| program.clone());
        let mut spec = CommandSpec::new(&found).args(args.iter().cloned());
        spec.cwd = Some(root.clone());
        let child = self.services.processes.spawn(&spec).map_err(|error| format!("could not start the agent: {error}"))?;
        let agent = &mut self.agent;
        agent.generation += 1;
        let (outbox, waker, generation) = (agent.outbox.clone(), self.waker.clone(), agent.generation);
        let sink = Arc::new(move |event| {
            if let Ok(outbox) = outbox.lock() {
                let _ = outbox.send((generation, event));
            }

            waker();
        });
        let stream = Arc::new(JsonStream::start_with(child, sink, Framing::Lines));
        let client = AgentClient::new(Box::new(StreamOutbox(stream.clone())), &root, agent.mcp_bridge.clone().into_iter().collect());
        agent.say(Speaker::Info, format!("Starting {}\u{2026}", spec.display()));
        agent.active = Some(Active { client, stream, name: crate::agents::name_of(command.as_deref().unwrap_or_default()) });
        Ok(())
    }

    pub fn stop_agent(&mut self) {
        self.stop_agent_terminal();

        if let Some(active) = self.agent.active.take() {
            active.stream.kill();
            self.agent.permission = None;
            self.agent.queued = None;
            self.agent.turns += 1;
            self.agent.say(Speaker::Info, format!("{} stopped", active.name));
        }
    }

    /// Sends a message to the agent, starting it first if needed.
    pub fn agent_prompt(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim();

        if self.agent_run().is_some_and(|run| run.terminal) {
            return Err("the agent runs in a terminal: type in the Agent tab, or send text with the tool agent.terminal_send".to_string());
        }

        if text.is_empty() || self.agent.is_busy() {
            return Err(if text.is_empty() { "the message is empty" } else { "the agent is still working on the previous message" }.to_string());
        }

        self.start_agent()?;
        self.agent.say(Speaker::User, text);
        let sent = self.agent.active.as_mut().is_some_and(|active| active.client.prompt(text));

        if !sent {
            self.agent.queued = Some(text.to_string());
        }

        self.request_redraw();
        Ok(())
    }

    /// Cancels the turn in progress.
    pub fn agent_cancel(&mut self) {
        self.agent.queued = None;
        self.agent_permission(None);

        if let Some(active) = &mut self.agent.active {
            active.client.cancel();
        }
    }

    /// Answers the pending permission request with an option, or cancels it.
    pub fn agent_permission(&mut self, option: Option<usize>) {
        let Some(permission) = self.agent.permission.take() else {
            return;
        };
        let chosen = option.and_then(|index| permission.options.get(index));

        if let Some(active) = &self.agent.active {
            active.client.respond_permission(&permission.request, chosen.map(|option| option.id.as_str()));
        }

        self.agent.say(Speaker::Info, format!("{}: {}", permission.title, chosen.map_or("cancelled", |option| option.name.as_str())));
        self.request_redraw();
    }

    /// Applies messages from the agent's reader threads.
    pub(crate) fn drain_agent_events(&mut self) {
        while let Ok((generation, event)) = self.agent.inbox.try_recv() {
            if generation != self.agent.generation {
                continue;
            }

            match event {
                StreamEvent::Message(message) => self.agent_message(&message),
                StreamEvent::Stderr(line) => {
                    let excess = (self.agent.stderr.len() + 1).saturating_sub(STDERR_TAIL);
                    self.agent.stderr.drain(..excess);
                    self.agent.stderr.push(line);
                }
                StreamEvent::Closed if self.agent.is_running() => {
                    let detail = std::mem::take(&mut self.agent.stderr).join("\n");
                    self.agent.say(Speaker::Error, format!("The agent exited.\n{detail}"));
                    self.agent_news(AgentNews::Ended);
                    self.stop_agent();
                }
                StreamEvent::Closed => {}
            }

            self.request_redraw();
        }
    }

    pub(crate) fn agent_message(&mut self, message: &Value) {
        let events = match &mut self.agent.active {
            Some(active) => active.client.handle(message),
            None => return,
        };

        for event in events {
            self.agent_event(event);
        }
    }

    fn agent_event(&mut self, event: AcpEvent) {
        match event {
            AcpEvent::Ready => self.agent_ready(),
            AcpEvent::Message(text) => self.agent.stream(Speaker::Agent, &text),
            AcpEvent::Thought(text) => self.agent.stream(Speaker::Thought, &text),
            AcpEvent::ToolCall { id, title, status } => self.agent.tool(id, &title, &status),
            AcpEvent::Plan(entries) => {
                let lines: Vec<String> =
                    entries.iter().map(|entry| format!("[{}] {}", if entry.status == "completed" { "x" } else { " " }, entry.content)).collect();
                self.agent.say(Speaker::Info, format!("Plan:\n{}", lines.join("\n")));
            }
            AcpEvent::Permission { request, title, options } => {
                self.agent.permission = Some(PendingPermission { request, title: title.clone(), options });
                self.agent_news(AgentNews::Asks(title));
            }
            AcpEvent::ReadFile { request, path, line, limit } => {
                let answer = self.agent_read(&path, line, limit).map(|content| json!({ "content": content }));
                self.agent_reply(&request, answer);
            }
            AcpEvent::WriteFile { request, path, content } => {
                self.agent_write_requested(request, &path, content);
            }
            AcpEvent::TurnEnded { stop_reason } => {
                self.agent.turns += 1;
                self.agent.permission = None;
                self.agent.reviews.clear();
                self.agent.changes.stale = true;

                self.agent_turn_ended(&stop_reason);
            }
            AcpEvent::Failed(message) => {
                self.agent.turns += 1;
                self.agent.queued = None;
                self.agent.say(Speaker::Error, message.clone());
                self.agent_news(AgentNews::Failed(message));
            }
        }
    }

    fn agent_turn_ended(&mut self, reason: &str) {
        if reason == "end_turn" {
            return self.agent_news(AgentNews::Done);
        }

        let note = format!("Turn ended: {reason}");
        self.agent.say(Speaker::Info, note.clone());

        // The user who cancelled it knows.
        if reason != "cancelled" {
            self.agent_news(AgentNews::Failed(note));
        }
    }

    fn agent_ready(&mut self) {
        let name = self.agent.active.as_ref().map(|active| active.name.clone()).unwrap_or_default();
        self.agent.say(Speaker::Info, format!("{name} is ready"));

        if let Some(text) = self.agent.queued.take() {
            if let Some(active) = &mut self.agent.active {
                active.client.prompt(&text);
            }
        }
    }

    pub(crate) fn agent_reply(&mut self, request: &Value, answer: Result<Value, String>) {
        let Some(active) = &self.agent.active else {
            return;
        };

        match answer {
            Ok(result) => active.client.reply(request, result),
            Err(message) => active.client.reply_error(request, &message),
        }
    }

    /// Normalized `path` if it lies inside the open folder.
    pub(crate) fn workspace_path(&self, path: &str) -> Result<String, String> {
        let path = self.services.fs.absolute(path);
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or_default();

        match path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/')) {
            true => Ok(path),
            false => Err(format!("{path} is outside the open folder")),
        }
    }

    /// File text for the agent: the editor's unsaved text if the file is open.
    fn agent_read(&mut self, path: &str, line: Option<usize>, limit: Option<usize>) -> Result<String, String> {
        let path = self.agent_path(path)?;
        let text = match self.rope_of(&path) {
            Some(rope) => rope.to_string(),
            None => self.services.fs.read_to_string(&path).map_err(|error| error.to_string())?,
        };

        if line.is_none() && limit.is_none() {
            return Ok(text);
        }

        let lines = text.split_inclusive('\n').skip(line.unwrap_or(1).saturating_sub(1)).take(limit.unwrap_or(usize::MAX));
        Ok(lines.collect())
    }

    /// Writes a file for the agent; an open file changes in its editor, as
    /// one undoable edit, and is saved.
    pub(crate) fn agent_write(&mut self, path: &str, content: &str) -> Result<(), String> {
        let path = self.agent_path(path)?;
        self.keep_version(&path, crate::local_history::Reason::Agent);

        if let Some(index) = self.editors.find_path(&path) {
            let end = self.editors.document(index).map_or(0, |document| document.rope().len_chars());
            self.apply_edits_to_tab(index, vec![Edit::new(0, end, content)]).map_err(|error| error.to_string())?;
            self.agent.changes.agent_writes = true;
            let saved = self.save_tab(index).map_err(|error| error.to_string());
            self.agent.changes.agent_writes = false;
            return saved;
        }

        self.services.fs.write(&path, content.as_bytes()).map_err(|error| error.to_string())
    }

    /// Runs an action and shows its error, if any, in the status bar.
    fn report(&mut self, action: impl FnOnce(&mut Ide) -> Result<String, String>) {
        if let Err(message) = action(self) {
            self.set_status(message);
        }
    }

    /// Keys of the focused Agent tool window; false when not handled.
    pub(crate) fn agent_key(&mut self, press: &KeyPress) -> bool {
        if self.focus != Focus::Panel("agent".into()) {
            return false;
        }

        if self.agent.term.session.is_some() {
            return self.agent_terminal_key(press);
        }

        let line_break = press.key == Key::Enter && press.modifiers.shift;

        if press.modifiers.is_command() && press.text.is_none() || line_break {
            let typed = KeyPress { text: line_break.then(|| "\n".to_string()), key: if line_break { Key::Space } else { press.key }, ..press.clone() };
            self.request_redraw();
            return self.type_in(FieldId::AgentMessage, &typed) != FieldKey::Ignored;
        }

        let digit = press.text.as_deref().and_then(|text| text.parse::<usize>().ok()).filter(|digit| *digit >= 1);

        match (press.key, &press.text) {
            (_, Some(_)) if !self.agent.reviews.is_empty() && matches!(digit, Some(1 | 2)) => self.report(|ide| ide.agent_review(digit == Some(1))),
            (_, Some(_)) if self.agent.permission.is_some() && digit.is_some() => self.agent_permission(digit.map(|digit| digit - 1)),
            (Key::Escape, _) if self.agent.is_busy() => self.agent_cancel(),
            (Key::Escape, _) => self.hide_agent_page(),
            (Key::Enter, _) => self.agent_submit(),
            _ => return self.typed_for_agent(press),
        }

        self.request_redraw();
        true
    }

    /// A key for the message field.
    fn typed_for_agent(&mut self, press: &KeyPress) -> bool {
        self.request_redraw();
        self.type_in(FieldId::AgentMessage, press) != FieldKey::Ignored
    }

    fn agent_submit(&mut self) {
        if self.agent_command().is_none() {
            return crate::commands::open_popup(self, crate::popup::PopupMode::Agents);
        }

        let text = self.agent.input.take();

        if let Err(error) = self.agent_prompt(&text) {
            self.agent.input = text.into();
            self.set_status(error);
        }
    }

    /// A click on a row: permission rows choose their option.
    pub(crate) fn activate_agent_row(&mut self, index: usize) {
        let row = self.agent_rows().get(index).cloned();

        match row {
            Some((_, Some(option))) if !self.agent.reviews.is_empty() => self.report(|ide| ide.agent_review(option == 0)),
            Some((_, Some(option))) => self.agent_permission(Some(option)),
            Some((PanelLine { location: Some(location), .. }, None)) => {
                self.report(|ide| ide.open_location(&location).map(|_| String::new()).map_err(|error| error.to_string()))
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new()
            .with_file("/w/a.txt", "one\ntwo\nthree\n")
            .with_file("/w/.aide/settings.toml", "[agent]\ncommand = [\"helper\", \"acp\"]\n")
            .with_file("/x/secret.txt", "no");
        let mut ide = Ide::new(test_services_with(fs, MockProcessHost::new().on("helper acp", MockRun::ok(""))));
        ide.open_folder("/w").unwrap();
        ide
    }

    /// Starts the agent with a queued prompt and completes the handshake.
    fn prompted() -> Ide {
        let mut ide = ide();
        ide.agent_prompt("hello").unwrap();
        assert!(ide.agent.is_busy() && !ide.agent.is_ready());
        ide.agent_message(&json!({ "id": 1, "result": { "protocolVersion": 1 } }));
        ide.agent_message(&json!({ "id": 2, "result": { "sessionId": "s" } }));
        assert!(ide.agent.is_ready() && ide.agent.is_busy());
        ide
    }

    fn update(ide: &mut Ide, update: Value) {
        ide.agent_message(&json!({ "method": "session/update", "params": { "update": update } }));
    }

    fn texts(ide: &Ide) -> Vec<String> {
        ide.agent_rows().into_iter().map(|(line, _)| line.text).collect()
    }

    #[test]
    fn a_turn_streams_into_the_transcript() {
        let mut ide = prompted();
        update(&mut ide, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Hi " } }));
        update(&mut ide, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "there" } }));
        update(&mut ide, json!({ "sessionUpdate": "tool_call", "toolCallId": "t", "title": "Read a.txt", "status": "pending" }));
        update(&mut ide, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t", "status": "completed" }));
        let turns = ide.agent.turns;
        ide.agent_message(&json!({ "id": 3, "result": { "stopReason": "end_turn" } }));
        assert_eq!((ide.agent.turns, ide.agent.is_busy()), (turns + 1, false));
        let rows = texts(&ide);
        assert_eq!(rows[1..5], ["\u{203A} hello", "helper is ready", "  Hi there", "  \u{2699} Read a.txt  \u{2014} completed"]);
    }

    #[test]
    fn file_requests_stay_inside_the_workspace() {
        let mut ide = prompted();
        assert_eq!(ide.agent_read("/w/a.txt", Some(2), Some(1)).unwrap(), "two\n");
        assert!(ide.agent_read("/x/secret.txt", None, None).is_err());
        assert!(ide.agent_write("/w/../x/secret.txt", "changed").is_err());
        ide.open_file("/w/a.txt").unwrap();
        ide.agent_write("/w/a.txt", "new text\n").unwrap();
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "new text\n");
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "new text\n");
        ide.agent_write("/w/b.txt", "made").unwrap();
        assert_eq!(ide.agent_read("/w/b.txt", None, None).unwrap(), "made");
    }

    #[test]
    fn permission_requests_are_answered_from_the_panel() {
        let mut ide = prompted();
        let options = json!([{ "optionId": "y", "name": "Allow", "kind": "allow_once" }, { "optionId": "n", "name": "Reject", "kind": "reject_once" }]);
        ide.agent_message(
            &json!({ "id": 50, "method": "session/request_permission", "params": { "toolCall": { "title": "Write a.txt" }, "options": options } }),
        );
        let rows = ide.agent_rows();
        let option = rows.iter().position(|(_, option)| *option == Some(1)).unwrap();
        assert_eq!(rows[option].0.text, "  [2] Reject");
        ide.activate_agent_row(option);
        assert!(ide.agent.permission.is_none());
        assert_eq!(ide.agent.transcript.last().unwrap().text, "Write a.txt: Reject");
    }

    #[test]
    fn wraps_long_text_at_spaces() {
        assert_eq!(wrap("one two three\nfour", 7), ["one two", "three", "four"]);
        assert_eq!(wrap("", 7), Vec::<String>::new());
    }

    #[test]
    fn typing_in_the_panel_builds_and_sends_the_prompt() {
        let mut ide = ide();
        ide.show_agent_page();
        let key = |key: Key, text: Option<&str>| KeyPress { key, modifiers: Default::default(), text: text.map(str::to_string) };
        assert!(ide.agent_key(&key(Key::Char('h'), Some("h"))));
        assert!(ide.agent_key(&key(Key::Char('i'), Some("i"))));
        assert!(ide.agent_key(&key(Key::Char('x'), Some("x"))));
        assert!(ide.agent_key(&key(Key::Backspace, None)));
        assert!(ide.agent_key(&key(Key::Enter, None)));
        assert_eq!((ide.agent.input.as_str(), ide.agent.transcript.last().unwrap().text.as_str()), ("", "hi"));
    }

    #[test]
    fn writes_wait_for_review_and_can_be_rejected() {
        let mut ide = prompted();
        let write = |id: u64, content: &str| json!({ "id": id, "method": "fs/write_text_file", "params": { "sessionId": "s", "path": "/w/a.txt", "content": content } });
        ide.agent_message(&write(60, "one\n2\nthree\n"));
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "one\ntwo\nthree\n");
        let rows = texts(&ide);
        let start = rows.iter().position(|row| row.starts_with("Review change to a.txt (+1 \u{2212}1)")).unwrap();
        assert_eq!(rows[start + 1..start + 8], ["  @@ line 1 @@", "    one", "  - two", "  + 2", "    three", "  [1] Accept", "  [2] Reject"]);
        ide.agent_review(false).unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "one\ntwo\nthree\n");
        ide.agent_message(&write(61, "one\n2\nthree\n"));
        ide.focus = Focus::Panel("agent".into());
        ide.agent_key(&KeyPress { key: Key::Char('1'), text: Some("1".into()), modifiers: Default::default() });
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "one\n2\nthree\n");
        assert!(ide.agent.reviews.is_empty() && ide.agent_review(true).is_err());
    }

    #[test]
    fn review_can_be_switched_off() {
        let mut ide = prompted();
        ide.settings.project.agent.review_edits = Some(false);
        ide.agent_message(&json!({ "id": 62, "method": "fs/write_text_file", "params": { "sessionId": "s", "path": "/w/a.txt", "content": "now\n" } }));
        assert_eq!(ide.services.fs.read_to_string("/w/a.txt").unwrap(), "now\n");
    }

    #[test]
    fn a_word_longer_than_a_row_is_cut() {
        assert_eq!(wrap("see C:/a/very/long/path.txt now", 10), ["see", "C:/a/very/", "long/path.", "txt now"]);
        assert_eq!(wrap("", 10), Vec::<String>::new());
        assert_eq!(wrap("a\n\nb", 10), ["a", "", "b"]);
    }
}
