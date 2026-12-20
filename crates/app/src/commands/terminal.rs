use super::toggle_tool_window;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const DEFAULT_TAIL: usize = 200;

#[derive(Deserialize, JsonSchema)]
struct RunArgs {
    /// One command line for the shell.
    command: String,
    /// How long to wait for it to finish (default 60000).
    timeout_ms: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
struct OutputArgs {
    /// Number of trailing lines (default 200).
    tail: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct InputArgs {
    /// Text for the standard input of the running program; include `\n` to end a line.
    text: String,
}

fn output_from(ide: &Ide, first: usize) -> Value {
    let lines = &ide.terminal.lines;
    json!({ "finished": !ide.terminal.is_busy(), "running": ide.terminal.is_running(), "output": lines[first.min(lines.len())..] })
}

fn register_tools(registry: &mut Registry<Ide>) {
    let run = ToolSpec::new(
        "terminal.run",
        Level::Execute,
        "Runs a command line in the IDE's shell (state such as the directory persists between calls), waits for it and returns its output.",
    );
    registry.add_outcome(run, |ide: &mut Ide, args: RunArgs| {
        ide.terminal_run(&args.command).map_err(ToolError::failed)?;
        let (first, target) = (ide.terminal.lines.len(), ide.terminal.sent);
        let deadline = ide.services.clock.now_ms() + args.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            let expired = ide.services.clock.now_ms() > deadline;
            (ide.terminal.finished >= target || expired).then(|| Ok(output_from(ide, first)))
        })))
    });
    let output = ToolSpec::new("terminal.output", Level::Read, "The last lines of the Terminal tool window.");
    registry.add(output, |ide: &mut Ide, args: OutputArgs| Ok(output_from(ide, ide.terminal.lines.len().saturating_sub(args.tail.unwrap_or(DEFAULT_TAIL)))));
    let input = ToolSpec::new("terminal.send_input", Level::Execute, "Writes text to the program that is running in the shell.");
    registry.add(input, |ide: &mut Ide, args: InputArgs| ide.terminal_input(&args.text).map_err(ToolError::failed));
}

#[derive(Deserialize, JsonSchema)]
struct InstallArgs {
    /// One tool to install (rust-analyzer, gopls or dlv); without it every missing tool that has an installer.
    tool: Option<String>,
}

fn register_toolchain(registry: &mut Registry<Ide>) {
    registry.toolset("toolchain", "The external tools AIDE uses (compilers, language servers, debug adapters): which are installed and how to add the rest.");
    let status =
        ToolSpec::new("toolchain.status", Level::Read, "Lists the tools AIDE uses, whether each is installed, and the command or hint for installing it.");
    registry.add(status, |ide: &mut Ide, _: NoArgs| Ok(ide.toolchain_status()));
    let show = ToolSpec::new("toolchain.show_status", Level::Edit, "Writes the tool list into the Terminal tool window.").command("Show Toolchain Status");
    registry.add(show, |ide: &mut Ide, _: NoArgs| {
        ide.show_toolchain_status();
        Ok(())
    });
    let install = ToolSpec::new(
        "toolchain.install",
        Level::System,
        "Downloads and installs missing tools by running their installers (rustup, go install) in the Terminal tool window. Returns the commands started.",
    )
    .command("Install Missing Tools");
    registry.add(install, |ide: &mut Ide, args: InstallArgs| ide.install_tools(args.tool.as_deref()).map_err(ToolError::failed));
}

pub fn register(registry: &mut Registry<Ide>) {
    register_toolchain(registry);
    registry.toolset("terminal", "The Terminal tool window: run shell command lines and read their output.");
    register_tools(registry);
    let toggle = ToolSpec::new("window.toggle_terminal", Level::Edit, "Shows or hides the Terminal tool window and starts its shell.")
        .command("Toggle Terminal Tool Window");
    registry.add(toggle, |ide: &mut Ide, _: NoArgs| {
        toggle_tool_window(ide, "terminal");
        ide.start_terminal().map_err(ToolError::failed)
    });
    let restart =
        ToolSpec::new("terminal.restart", Level::Execute, "Stops the shell with everything it runs and starts a new one.").command("Terminal: Restart Shell");
    registry.add(restart, |ide: &mut Ide, _: NoArgs| {
        ide.stop_terminal();
        ide.start_terminal().map_err(ToolError::failed)
    });
    let clear = ToolSpec::new("terminal.clear", Level::Edit, "Clears the output of the Terminal tool window.").command("Terminal: Clear");
    registry.add(clear, |ide: &mut Ide, _: NoArgs| {
        ide.terminal.lines.clear();
        ide.request_redraw();
        Ok(())
    });
}
