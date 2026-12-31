//! Commands for several agents at once, each in a git worktree.

use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const TIMEOUT_MS: u64 = 120_000;

#[derive(Deserialize, JsonSchema)]
struct BranchArgs {
    /// Name of the branch; a worktree or a branch of that name is used
    /// when there is one.
    branch: String,
}

#[derive(Deserialize, JsonSchema)]
struct NumberArgs {
    /// `number` from `agent.crew`; 0 is the agent of the project folder.
    number: usize,
}

#[derive(Deserialize, JsonSchema)]
struct MergeArgs {
    /// Commits what is not committed yet with this message first.
    message: Option<String>,
}

fn crew(ide: &Ide) -> Value {
    let row = |member: crate::worktrees::Member| {
        json!({ "number": member.number, "label": member.label, "folder": member.folder, "in_front": member.in_front, "running": member.running,
            "busy": member.busy, "wants_attention": member.wants_attention, "changed_files": member.changed })
    };
    json!(ide.crew().into_iter().map(row).collect::<Vec<_>>())
}

/// Starts git's work on a worktree and waits for its end.
fn wait_for(ide: &mut Ide, start: impl FnOnce(&mut Ide) -> Result<(), String>) -> Result<Outcome<Ide>, ToolError> {
    let (before, deadline) = (ide.vcs.crew.done, ide.services.clock.now_ms() + TIMEOUT_MS);
    start(ide).map_err(ToolError::failed)?;
    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
        if ide.vcs.crew.done == before {
            return (ide.services.clock.now_ms() > deadline).then(|| Err(ToolError::failed("git is still busy")));
        }

        Some(ide.vcs.crew.error.clone().map_or(Ok(crew(ide)), |error| Err(ToolError::failed(error))))
    })))
}

type Action = fn(&mut Ide) -> Result<(), String>;

const ACTIONS: [(&str, &str, &str, Action); 6] = [
    (
        "agent.new_worktree_prompt",
        "New Agent in a Worktree...",
        "Asks for a branch and starts another agent in a git worktree of its own.",
        Ide::prompt_worktree,
    ),
    ("agent.next", "Next Agent", "Shows the next of the agents on the Agent page.", Ide::next_agent),
    (
        "agent.open_worktree",
        "Open Agent's Worktree in a New Window",
        "Opens the worktree of the agent in front as a project in a new window.",
        Ide::open_worktree,
    ),
    (
        "agent.merge_worktree_prompt",
        "Merge Agent's Worktree...",
        "Merges the branch of the agent in front into the branch of the project folder; asks for a commit message first when it has uncommitted changes.",
        Ide::prompt_merge_worktree,
    ),
    (
        "agent.remove_worktree_prompt",
        "Remove Agent's Worktree...",
        "Asks before stopping the agent in front and removing its worktree.",
        Ide::prompt_remove_worktree,
    ),
    ("agent.close_worktree", "Close Agent of the Worktree", "Stops the agent in front and takes it off the list; its worktree stays on disk.", |ide| {
        ide.close_worktree().map(|_| ())
    }),
];

pub fn register(registry: &mut Registry<Ide>) {
    for (name, title, about, action) in ACTIONS {
        registry.add(ToolSpec::new(name, Level::Execute, about).command(title), move |ide: &mut Ide, _: NoArgs| action(ide).map_err(ToolError::failed));
    }

    let list = "The agents of this window: the one of the project folder (0) and those in git worktrees, with their branch, folder and state.";
    registry.add(ToolSpec::new("agent.crew", Level::Read, list), |ide: &mut Ide, _: NoArgs| Ok(crew(ide)));
    let new = "Makes a git worktree for a branch beside the repository and starts another agent in it, which comes to the front.";
    registry.add_outcome(ToolSpec::new("agent.new_worktree", Level::Execute, new), |ide: &mut Ide, args: BranchArgs| {
        wait_for(ide, |ide| ide.new_worktree(&args.branch))
    });
    let switch = "Brings another agent to the front; the other agent.* tools act on that one.";
    registry.add(ToolSpec::new("agent.switch", Level::Edit, switch), |ide: &mut Ide, args: NumberArgs| {
        ide.show_agent_page();
        ide.switch_agent(args.number).map_err(ToolError::failed)
    });
    let merge = "Merges the branch of the agent in front into the branch of the project folder.";
    registry.add_outcome(ToolSpec::new("agent.merge_worktree", Level::Execute, merge), |ide: &mut Ide, args: MergeArgs| {
        super::git_change::wait_for_git(ide, |ide| ide.merge_worktree(args.message.as_deref()))
    });
    let remove = "Stops the agent in front and removes its worktree, and its branch if that is merged. Refused while there are uncommitted changes.";
    registry.add_outcome(ToolSpec::new("agent.remove_worktree", Level::Execute, remove), |ide: &mut Ide, _: NoArgs| wait_for(ide, Ide::remove_worktree));
}
