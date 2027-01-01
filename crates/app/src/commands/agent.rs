use crate::agent::Speaker;
use crate::ide::Ide;
use crate::term_session::TermPlace;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const TURN_TIMEOUT_MS: u64 = 600_000;
const READ_TIMEOUT_MS: u64 = 60_000;

#[derive(Deserialize, JsonSchema)]
struct PromptArgs {
    /// The message for the agent.
    text: String,
    /// How long to wait for the agent to finish its turn (default 600000).
    timeout_ms: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
struct PermissionArgs {
    /// 1-based number of the option to choose; omit to cancel the request.
    option: Option<usize>,
}

/// Transcript entries from `first` on, plus what the agent waits for.
fn status(ide: &Ide, first: usize) -> Value {
    let agent = &ide.agent;
    let speaker = |speaker: Speaker| format!("{speaker:?}").to_lowercase();
    let entries: Vec<Value> = agent.transcript.iter().skip(first).map(|entry| json!({ "speaker": speaker(entry.speaker), "text": entry.text })).collect();
    let permission = agent.permission.as_ref().map(|permission| json!({ "title": permission.title, "options": permission.options }));
    let diff = |review: &crate::agent_review::PendingWrite| review.diff.iter().map(|line| format!("{:?} {}", line.kind, line.text)).collect::<Vec<_>>();
    let review = agent.reviews.front().map(|review| json!({ "path": review.path, "added": review.added, "removed": review.removed, "diff": diff(review) }));
    let run = ide.agent_run();
    let name = run.as_ref().map(|run| crate::agents::name_of(&run.command));
    let (command, terminal) = (run.as_ref().map(|run| &run.command), run.as_ref().is_some_and(|run| run.terminal));
    json!({ "agent": name, "number": agent.number, "folder": ide.agent_home(), "command": command, "terminal": terminal, "running": agent.is_running(), "ready": agent.is_ready(), "busy": agent.is_busy(), "permission": permission, "review": review, "transcript": entries })
}

#[derive(Deserialize, JsonSchema)]
struct ReviewArgs {
    /// True writes the change; false tells the agent it was rejected.
    accept: bool,
}

fn register_window_tools(registry: &mut Registry<Ide>) {
    let focus = ToolSpec::new("agent.focus", Level::Edit, "Shows the Agent tab over the editor area and puts the keyboard in its message field.")
        .command("Message Agent");
    registry.add(focus, |ide: &mut Ide, _: NoArgs| {
        ide.show_agent_page();
        Ok(())
    });
    let toggle = ToolSpec::new("window.toggle_agent", Level::Edit, "Switches between the Agent tab and the files.").command("Toggle Agent Tab");
    registry.add(toggle, |ide: &mut Ide, _: NoArgs| {
        ide.toggle_agent_page();
        Ok(())
    });
}

#[derive(Deserialize, JsonSchema)]
struct SelectArgs {
    /// Id from `agent.available`, e.g. `claude`, `codex`, `opencode`; with
    /// `-terminal` at its end (`claude-terminal`) the agent's own program
    /// runs in a terminal.
    id: String,
}

/// The agents that can be started here, the known ones that are not
/// installed, and the one in use.
fn available(ide: &Ide) -> Value {
    let current = ide.agent_run();
    let choice = |choice: crate::agents::AgentChoice| json!({ "id": choice.id, "name": choice.name, "terminal": choice.terminal, "command": choice.command, "note": choice.note, "in_use": current == Some(choice.run()) });
    let found: Vec<Value> = ide.agent_choices().into_iter().map(choice).collect();
    json!({ "found": found, "not_found": ide.agents_not_found() })
}

fn register_choice_tools(registry: &mut Registry<Ide>) {
    let list = "The coding agents found on this computer with the command that starts each, the known agents that are not installed, and the one in use.";
    registry.add(ToolSpec::new("agent.available", Level::Read, list), |ide: &mut Ide, _: NoArgs| Ok(available(ide)));
    let select =
        "Talks to another agent from now on: stops the running one, keeps the choice in the user settings and starts it. Does not wait for it to be ready.";
    registry
        .add(ToolSpec::new("agent.select", Level::Execute, select), |ide: &mut Ide, args: SelectArgs| ide.select_agent(&args.id).map_err(ToolError::failed));
    let choose =
        ToolSpec::new("agent.choose", Level::Edit, "Opens the list of the coding agents found on this computer, to choose one.").command("Choose Agent...");
    registry.add(choose, |ide: &mut Ide, _: NoArgs| {
        super::open_popup(ide, crate::popup::PopupMode::Agents);
        Ok(())
    });
    let restart =
        ToolSpec::new("agent.restart", Level::Execute, "Stops the agent and starts it again with an empty conversation.").command("New Agent Session");
    registry.add(restart, |ide: &mut Ide, _: NoArgs| ide.restart_agent().map_err(ToolError::failed));
}

#[derive(Deserialize, JsonSchema)]
struct SendArgs {
    /// What to type. With `raw`, control characters and escape sequences
    /// are sent as they are (`\r` is the Enter key, `\u001b` Escape).
    text: String,
    /// Send the text byte for byte instead of as a paste (default false).
    #[serde(default)]
    raw: bool,
}

/// The questions AIDE writes down for the agent: tool, title, what it
/// asks about.
type Question = (&'static str, &'static str, &'static str, fn(&mut Ide) -> Result<(), String>);

const QUESTIONS: [Question; 17] = [
    (
        "agent.ask",
        "Ask Agent About This",
        "what has the keyboard: a problem, the last run, the paused program, what the Git window shows, or the code at the caret",
        Ide::ask_agent_here,
    ),
    ("agent.ask_about_code_list", "Ask Agent About Code...", "the code at the caret, from a list", Ide::ask_about_code_list),
    ("agent.explain_code", "Explain Code with Agent", "what the selected code or the function around the caret does", Ide::ask_to_explain),
    ("agent.change_code", "Change Code with Agent...", "a change to the selected code or the function around the caret, to be typed", Ide::ask_to_change),
    ("agent.write_tests", "Write Tests with Agent", "tests for the selected code or the function around the caret", Ide::ask_for_tests),
    ("agent.ask_about_code", "Ask Agent Something About Code...", "the selected code, with a question to be typed", |ide| ide.ask_about_code("")),
    ("agent.fix_problem", "Fix Problem with Agent", "the problems selected in the Problems window, or those of the caret's line", Ide::ask_to_fix_problem),
    ("agent.ask_about_run", "Ask Agent About the Last Run", "how the last run, build or test run ended", Ide::ask_about_run),
    ("agent.ask_about_stop", "Ask Agent Why the Program Stopped", "why the program is paused, with its stack and values", Ide::ask_about_stop),
    ("agent.review_my_changes", "Review My Changes with Agent", "mistakes, leftovers and missing tests in what Commit would take", Ide::ask_to_review_changes),
    ("agent.explain_change", "Explain Change with Agent", "what the change of the files selected in the Git window does", Ide::ask_to_explain_change),
    ("agent.ask_about_change", "Ask Agent About a Change...", "the change of the files selected in the Git window, with a question to be typed", |ide| {
        ide.ask_about_change("")
    }),
    ("agent.explain_commit", "Explain Commit with Agent", "what the commit selected in the Git window changes, and why", Ide::ask_to_explain_commit),
    ("agent.review_commit", "Review Commit with Agent", "mistakes and missing tests in the commit selected in the Git window", Ide::ask_to_review_commit),
    ("agent.ask_about_commit", "Ask Agent About a Commit...", "the commit selected in the Git window, with a question to be typed", |ide| {
        ide.ask_about_commit("")
    }),
    (
        "agent.resolve_conflict",
        "Resolve Merge Conflict with Agent",
        "the merge conflict at the caret, those of the open file, or those of the files selected in the Git window",
        Ide::ask_to_resolve,
    ),
    ("agent.ask_about_check", "Ask Agent Why the Check Failed", "the check selected in the GitHub tab, with what its log says", Ide::ask_about_check),
];

/// Answers a tool when what its question is about was read.
fn question_written(ide: &Ide) -> Outcome<Ide> {
    if !ide.is_reading_question() {
        return Outcome::Done(Value::Null);
    }

    let deadline = ide.services.clock.now_ms() + READ_TIMEOUT_MS;
    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let late = ide.services.clock.now_ms() > deadline;

        match ide.is_reading_question() {
            true => late.then(|| Err(ToolError::failed("what the question is about is still being read; it is written once that is done"))),
            false => Some(ide.question_ended().map(|_| Value::Null).map_err(ToolError::failed)),
        }
    }))
}

fn register_question_tools(registry: &mut Registry<Ide>) {
    for (name, title, about, ask) in QUESTIONS {
        let description =
            format!("Writes a question for the agent about {about}, and puts it into the message field or the agent's terminal. Does not send it.");
        registry.add_outcome(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| {
            ask(ide).map_err(ToolError::failed)?;
            Ok(question_written(ide))
        });
    }
}

/// What a terminal shows.
pub(super) fn terminal_screen(ide: &Ide, place: TermPlace) -> Result<Value, ToolError> {
    let session = ide.term(place).ok_or_else(|| ToolError::failed("no terminal is open there"))?;
    let screen = &session.screen;
    let (rows, columns) = screen.size();
    let cursor = screen.cursor().map(|(row, column)| json!({ "line": row + 1, "column": column + 1 }));
    let exit = session.exited.map(|code| json!({ "code": code }));
    Ok(
        json!({ "name": session.name, "title": screen.title(), "rows": rows, "columns": columns, "cursor": cursor, "history": screen.history_len(), "ended": exit, "lines": screen.text() }),
    )
}

fn register_terminal_tools(registry: &mut Registry<Ide>) {
    let send = "Types into the terminal of the Agent tab, where the agent's own program runs: as a paste, or with `raw` byte for byte (keys such as Enter).";
    registry.add(ToolSpec::new("agent.terminal_send", Level::Execute, send), |ide: &mut Ide, args: SendArgs| {
        let sent = if args.raw { ide.send_term(TermPlace::Agent, &args.text) } else { ide.paste_term(TermPlace::Agent, &args.text) };
        sent.map_err(ToolError::failed)
    });
    let screen = "The text on the terminal of the Agent tab, its size, cursor and title, and whether the program has ended.";
    registry.add(ToolSpec::new("agent.terminal_screen", Level::Read, screen), |ide: &mut Ide, _: NoArgs| terminal_screen(ide, TermPlace::Agent));
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("agent", "The Agent tab: choose a coding agent found on this computer and talk to it, or run its own program in a terminal.");
    register_window_tools(registry);
    register_choice_tools(registry);
    register_terminal_tools(registry);
    register_question_tools(registry);
    let prompt = ToolSpec::new(
        "agent.prompt",
        Level::Execute,
        "Sends a message to the agent (starting it if needed) and waits for the end of its turn or a permission request. Returns the new transcript entries.",
    );
    registry.add_outcome(prompt, |ide: &mut Ide, args: PromptArgs| {
        let (first, turns) = (ide.agent.transcript.len(), ide.agent.turns);
        ide.agent_prompt(&args.text).map_err(ToolError::failed)?;
        let deadline = ide.services.clock.now_ms() + args.timeout_ms.unwrap_or(TURN_TIMEOUT_MS);
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            let done = ide.agent.turns != turns || ide.agent.permission.is_some() || !ide.agent.reviews.is_empty() || ide.services.clock.now_ms() > deadline;
            done.then(|| Ok(status(ide, first)))
        })))
    });
    let permission = ToolSpec::new("agent.permission", Level::Execute, "Answers the agent's pending permission request.");
    registry.add(permission, |ide: &mut Ide, args: PermissionArgs| {
        ide.agent_permission(args.option.map(|option| option.saturating_sub(1)));
        Ok(())
    });
    let review =
        ToolSpec::new("agent.review", Level::Execute, "Accepts or rejects the file change the agent is waiting to make (see `review` in agent.status).");
    registry.add(review, |ide: &mut Ide, args: ReviewArgs| ide.agent_review(args.accept).map_err(ToolError::failed));
    let state = ToolSpec::new("agent.status", Level::Read, "Whether the agent runs, what it waits for, and the whole conversation.");
    registry.add(state, |ide: &mut Ide, _: NoArgs| Ok(status(ide, 0)));
    let cancel = ToolSpec::new("agent.cancel", Level::Execute, "Cancels the agent's turn in progress.").command("Cancel Agent Turn");
    registry.add(cancel, |ide: &mut Ide, _: NoArgs| {
        ide.agent_cancel();
        Ok(())
    });
    let stop = ToolSpec::new("agent.stop", Level::Execute, "Stops the agent process.").command("Stop Agent");
    registry.add(stop, |ide: &mut Ide, _: NoArgs| {
        ide.stop_agent();
        Ok(())
    });
}
