use super::window::toggle_tool_window;
use crate::agent::Speaker;
use crate::ide::{Focus, Ide};
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const TURN_TIMEOUT_MS: u64 = 600_000;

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
    json!({ "running": agent.is_running(), "ready": agent.is_ready(), "busy": agent.is_busy(), "permission": permission, "review": review, "transcript": entries })
}

#[derive(Deserialize, JsonSchema)]
struct ReviewArgs {
    /// True writes the change; false tells the agent it was rejected.
    accept: bool,
}

fn register_window_tools(registry: &mut Registry<Ide>) {
    let focus = ToolSpec::new("agent.focus", Level::Edit, "Shows the Agent tool window and puts the keyboard in its prompt.").command("Ask Agent");
    registry.add(focus, |ide: &mut Ide, _: NoArgs| {
        ide.show_panel("agent");
        Ok(())
    });
    let toggle = ToolSpec::new("window.toggle_agent", Level::Edit, "Shows or hides the Agent tool window.").command("Toggle Agent Tool Window");
    registry.add(toggle, |ide: &mut Ide, _: NoArgs| {
        toggle_tool_window(ide, "agent");
        Ok(())
    });
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("agent", "The Agent tool window: talk to the external coding agent configured under [agent] in the settings.");
    register_window_tools(registry);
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

        if ide.focus == Focus::Panel("agent".into()) {
            ide.focus = Focus::Editor;
        }

        Ok(())
    });
}
