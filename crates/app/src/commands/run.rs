use super::window::toggle_tool_window;
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::run::{resolve_tool_path, ExitInfo};
use crate::run_custom::Scope;
use crate::term_session::TermPlace;
use aide_runner::{Action, Problem, RunConfig, Severity, TestResult};
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::json;

const DEFAULT_TAIL: usize = 60;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("run", "Run configurations detected from the project: start, stop, output and program input.");
    registry.toolset("build", "Build the project and collect compiler problems.");
    registry.toolset("test", "Run tests and read per-test results.");
    registry.toolset("diagnostics", "Problems from the last build, test run and syntax check.");
    registry.toolset("panel", "Keyboard navigation of list tool windows.");
    register_commands(registry);
    register_run_tools(registry);
    register_result_tools(registry);
}

fn command(registry: &mut Registry<Ide>, name: &str, title: &str, run: fn(&mut Ide) -> Result<(), ToolError>) {
    let spec = ToolSpec::new(name, Level::Execute, format!("{title} (same as the toolbar and keyboard action).")).command(title);
    registry.add(spec, move |ide: &mut Ide, _: NoArgs| run(ide));
}

fn register_commands(registry: &mut Registry<Ide>) {
    command(registry, "run.run", "Run", |ide| start_current(ide, None));
    command(registry, "run.build", "Build Project", |ide| start_current(ide, Some(Action::Build)));
    command(registry, "run.test", "Run All Tests", |ide| start_current(ide, Some(Action::Test)));
    command(registry, "run.failed_tests", "Run Failed Tests", |ide| {
        let config = ide.failed_tests_config().map_err(ToolError::failed)?;
        ide.start_config(config);
        Ok(())
    });
    command(registry, "run.current_file", "Run Current File", run_current_file);
    let stop = ToolSpec::new("run.stop", Level::Execute, "Stops the running program or build.").command("Stop");
    registry.add(stop, |ide: &mut Ide, _: NoArgs| {
        ide.stop_run();
        ide.stop_debug();
        Ok(())
    });
    register_selection(registry);

    for (id, title) in [("run", "Run"), ("problems", "Problems")] {
        let spec = ToolSpec::new(format!("window.toggle_{id}"), Level::Edit, format!("Shows or hides the {title} tool window."))
            .command(format!("Toggle {title} Tool Window"));
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            toggle_tool_window(ide, id);
            Ok(())
        });
    }

    for (name, title, delta) in [("panel.up", "Tool Window: Select Previous", -1), ("panel.down", "Tool Window: Select Next", 1)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title} row.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            ide.move_panel_selection(delta);
            Ok(())
        });
    }

    register_panel_text(registry);
    register_panel_levels(registry);

    let activate =
        ToolSpec::new("panel.activate", Level::Edit, "Jumps to the source position of the selected tool window row.").command("Tool Window: Jump to Source");
    registry.add(activate, |ide: &mut Ide, _: NoArgs| {
        ide.activate_panel_selection();
        Ok(())
    });
}

/// Choosing the run configuration.
fn register_selection(registry: &mut Registry<Ide>) {
    let menu = "Opens the list under the run configuration selector of the toolbar: every configuration by name, the one in use ticked, \
                and Edit Configurations... at the end. Choosing one makes it the one Run, Debug and Build use.";
    registry.add(ToolSpec::new("run.configuration_menu", Level::Edit, menu).command("Select Run Configuration..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_config_menu();
        Ok(())
    });
    let select = ToolSpec::new("run.select_configuration", Level::Edit, "Opens the run configuration chooser.").command("Run...");
    registry.add(select, |ide: &mut Ide, _: NoArgs| {
        super::open_popup(ide, PopupMode::Configs);
        Ok(())
    });
}

/// Opening and closing the levels of the call hierarchy.
fn register_panel_levels(registry: &mut Registry<Ide>) {
    for (name, open, what) in [
        ("panel.open_row", true, "Opens the level below the selected row of the call hierarchy."),
        ("panel.close_row", false, "Closes the level below the selected row of the call hierarchy."),
    ] {
        registry.add(ToolSpec::new(name, Level::Edit, what), move |ide: &mut Ide, _: NoArgs| Ok(json!({ "shown": ide.step_call_row(open) })));
    }
}

/// Selecting and copying the text of the tool windows.
fn register_panel_text(registry: &mut Registry<Ide>) {
    for (name, title, delta) in [("panel.extend_up", "Tool Window: Extend Selection Up", -1), ("panel.extend_down", "Tool Window: Extend Selection Down", 1)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title} by one row.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            ide.step_panel_selection(delta);
            Ok(())
        });
    }

    let all = ToolSpec::new("panel.select_all", Level::Edit, "Selects every row of the tool window.").command("Tool Window: Select All");
    registry.add(all, |ide: &mut Ide, _: NoArgs| {
        ide.select_whole_panel();
        Ok(())
    });
    let copy = "Copies the selected rows of the tool window (all of them when none is selected; in the Git tool window, the diff or commit shown). Returns how many lines.";
    registry.add(ToolSpec::new("panel.copy", Level::Edit, copy).command("Tool Window: Copy"), |ide: &mut Ide, _: NoArgs| {
        ide.copy_panel().map_err(ToolError::failed)
    });
}

/// Starts the selected configuration, or the first one of `action`.
fn start_current(ide: &mut Ide, action: Option<Action>) -> Result<(), ToolError> {
    let config = match action {
        Some(action) => ide.preferred(action),
        None => ide.run.current().cloned(),
    };
    let config = match config {
        Some(config) => config,
        None if action.is_none() => {
            let found = current_file_config(ide);
            found.map_err(|error| ToolError::failed(ide.no_config(format!("no run configuration was detected for this project, and {error}"))))?
        }
        None => return Err(ToolError::failed(ide.no_config("no run configuration was detected for this project"))),
    };
    ide.start_config(config);
    Ok(())
}

/// Selects and starts the configuration called `name`.
pub(crate) fn start_named(ide: &mut Ide, name: &str) -> Result<(), ToolError> {
    let config = ide.run.config(name).cloned().ok_or_else(|| ToolError::failed(ide.no_config(format!("no run configuration is called `{name}`"))))?;

    if config.action == Action::Run {
        ide.run.selected = Some(config.name.clone());
    }

    ide.start_config(config);
    Ok(())
}

/// Runs the entry point nearest above the caret, or the file's `main`.
fn run_current_file(ide: &mut Ide) -> Result<(), ToolError> {
    let config = current_file_config(ide).map_err(ToolError::failed)?;
    ide.start_config(config);
    Ok(())
}

/// Configuration for the entry point nearest above the caret, or for the
/// active file on its own.
pub(crate) fn current_file_config(ide: &mut Ide) -> Result<RunConfig, String> {
    let document = ide.editors.active_document().ok_or("no file is open")?;
    let path = document.path.clone().ok_or("the buffer has no file name")?;
    let caret_line = ide.caret_line();
    let entries = ide.entry_points_of(document);
    let entry = entries.iter().rfind(|entry| entry.line <= caret_line).or(entries.first());
    let config = entry.and_then(|entry| ide.config_for_entry(&path, entry)).or_else(|| ide.single_config(&path));
    config.ok_or_else(|| "this file has nothing to run".to_string())
}

#[derive(Deserialize, JsonSchema)]
struct StartArgs {
    /// Configuration name from `run.configurations`; defaults to the selected one.
    config: Option<String>,
    /// Wait for the run to end and return its result (default true).
    wait: Option<bool>,
    /// Lines of output to return when waiting (default 60).
    tail: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct TestArgs {
    /// Name of one test; all tests when omitted. One that the last test run told of runs again, whatever the language.
    name: Option<String>,
    /// Only the tests that failed in the last run.
    failed: Option<bool>,
    /// File containing the test, to run one of Cargo, Go or CMake that has not run yet.
    path: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TailArgs {
    /// Number of lines from the end (default 60).
    tail: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct InputArgs {
    /// Text written to the program's standard input; include `\n` to submit a line.
    text: String,
}

#[derive(Serialize)]
struct RunSummary {
    config: Option<String>,
    running: bool,
    exit: Option<ExitInfo>,
    problems: Vec<Problem>,
    tests: Vec<TestResult>,
    output: Vec<String>,
}

fn summary(ide: &Ide, tail: usize) -> RunSummary {
    let output = &ide.run.output;
    RunSummary {
        config: ide.run.running.as_ref().map(|config| config.name.clone()),
        running: ide.run.running.is_some(),
        exit: ide.run.last_exit,
        problems: ide.run.problems.clone(),
        tests: ide.run.tests.latest().cloned().collect(),
        output: output[output.len().saturating_sub(tail)..].iter().map(|line| line.text.clone()).collect(),
    }
}

/// Starts `config`; waits for the end of that very run when asked to.
fn run_outcome(ide: &mut Ide, config: RunConfig, wait: bool, tail: usize) -> Outcome<Ide> {
    if config.action == Action::Run && ide.run.config(&config.name).is_some() {
        ide.run.selected = Some(config.name.clone());
    }

    ide.start_config(config);
    let generation = ide.run.generation;

    if !wait {
        return Outcome::Done(json!(summary(ide, tail)));
    }

    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        if ide.run.generation != generation {
            return Some(Err(ToolError::failed("another run replaced this one")));
        }

        ide.run.running.is_none().then(|| Ok(json!(summary(ide, tail))))
    }))
}

fn pick(ide: &Ide, name: Option<&str>, action: Option<Action>) -> Result<RunConfig, ToolError> {
    let found = match (name, action) {
        (Some(name), _) => ide.run.config(name).cloned(),
        (None, Some(action)) => ide.preferred(action),
        (None, None) => ide.run.current().cloned(),
    };
    found.ok_or_else(|| ToolError::failed(ide.no_config("no matching run configuration; see run.configurations")))
}

fn register_run_tools(registry: &mut Registry<Ide>) {
    register_custom(registry);
    let configs = ToolSpec::new("run.configurations", Level::Read, "Lists the detected run, build and test configurations with their commands.");
    registry.add(configs, |ide: &mut Ide, _: NoArgs| {
        Ok(json!({ "selected": ide.run.current().map(|config| &config.name), "configurations": ide.run.configs, "warnings": ide.run.warnings }))
    });
    let refresh =
        ToolSpec::new("run.refresh", Level::Execute, "Detects run configurations again (after adding targets or files).").command("Reload Run Configurations");
    registry.add(refresh, |ide: &mut Ide, _: NoArgs| {
        ide.discover_run_configs();
        ide.is_trusted().then_some(()).ok_or_else(|| ToolError::failed(ide.no_config("")))
    });
    let start = ToolSpec::new("run.start", Level::Execute, "Builds and runs a configuration. Returns exit status, problems and the output tail.");
    registry.add_outcome(start, |ide: &mut Ide, args: StartArgs| {
        let config = pick(ide, args.config.as_deref(), None)?;
        Ok(run_outcome(ide, config, args.wait.unwrap_or(true), args.tail.unwrap_or(DEFAULT_TAIL)))
    });
    let build = ToolSpec::new("build.build", Level::Execute, "Builds the project (or a named build configuration) and returns the compiler problems.");
    registry.add_outcome(build, |ide: &mut Ide, args: StartArgs| {
        let config = pick(ide, args.config.as_deref(), Some(Action::Build))?;
        Ok(run_outcome(ide, config, args.wait.unwrap_or(true), args.tail.unwrap_or(DEFAULT_TAIL)))
    });
    let test = ToolSpec::new(
        "test.run",
        Level::Execute,
        "Runs all tests, one test function by name, or those that failed last (`failed`), and returns per-test results.",
    );
    registry.add_outcome(test, |ide: &mut Ide, args: TestArgs| {
        let config = test_config(ide, &args)?;
        Ok(run_outcome(ide, config, true, DEFAULT_TAIL))
    });
    let input = ToolSpec::new("run.send_input", Level::Execute, "Types text into the running program; end it with a newline to press Enter.");
    registry.add(input, |ide: &mut Ide, args: InputArgs| match ide.run.send_input(&args.text) {
        true => Ok(()),
        false => Err(ToolError::failed("no program is running")),
    });
    let paste =
        ToolSpec::new("run.paste", Level::Execute, "Types the text of the clipboard into the running program.").command("Paste into the Running Program");
    registry.add(paste, |ide: &mut Ide, _: NoArgs| {
        let text = ide.services.clipboard.get().unwrap_or_default();
        ide.paste_term(TermPlace::Run, &text).map_err(ToolError::failed)
    });
    let copy = ToolSpec::new("run.copy_selection", Level::Edit, "Copies what is selected on the screen of a running program that fills the Run window.");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| ide.copy_term(TermPlace::Run).map_err(ToolError::failed));
}

fn test_config(ide: &Ide, args: &TestArgs) -> Result<RunConfig, ToolError> {
    if args.failed == Some(true) {
        return ide.failed_tests_config().map_err(ToolError::failed);
    }

    let Some(name) = &args.name else {
        return pick(ide, None, Some(Action::Test));
    };

    if let Some(Ok(config)) = ide.run.tests.called(name).filter(|_| args.path.is_none()).map(|at| ide.tests_config(vec![at])) {
        return Ok(config);
    }

    let path = args.path.as_ref().map(|path| super::resolve_path(ide, path));
    let path = path.or_else(|| ide.editors.active_document().and_then(|document| document.path.clone()));
    let path = path.ok_or_else(|| ToolError::failed("`path` is needed to find the test's package"))?;
    let entry = aide_lang::EntryPoint { kind: aide_lang::EntryKind::Test, name: name.clone(), line: 0 };
    ide.config_for_entry(&path, &entry).ok_or_else(|| ToolError::failed("single tests are supported in Cargo, Go and CMake projects"))
}

#[derive(Deserialize, JsonSchema)]
struct ProblemArgs {
    /// Only problems of this file.
    path: Option<String>,
    /// `error` to leave out warnings.
    severity: Option<String>,
}

fn register_filter_toggles(registry: &mut Registry<Ide>) {
    for (name, title, errors) in
        [("diagnostics.toggle_errors_only", "Problems: Show Errors Only", true), ("diagnostics.toggle_current_file", "Problems: Show Current File Only", false)]
    {
        let spec = ToolSpec::new(name, Level::Edit, format!("Toggles the Problems window filter \"{title}\"; returns whether it is now on.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            let filter = &mut ide.problem_filter;
            let flag = if errors { &mut filter.errors_only } else { &mut filter.current_file };
            *flag = !*flag;
            let on = *flag;
            ide.dock.show("problems");
            ide.request_redraw();
            Ok(on)
        });
    }
}

fn register_result_tools(registry: &mut Registry<Ide>) {
    let status = ToolSpec::new("run.status", Level::Read, "Whether something is running, the last exit status, problems and test results.");
    registry.add(status, |ide: &mut Ide, _: NoArgs| Ok(summary(ide, 0)));
    let output = ToolSpec::new("run.output", Level::Read, "The last lines of the Run tool window.");
    registry.add(output, |ide: &mut Ide, args: TailArgs| Ok(summary(ide, args.tail.unwrap_or(DEFAULT_TAIL)).output));
    let results = ToolSpec::new("test.results", Level::Read, "Per-test outcomes of the last test run.");
    registry.add(results, |ide: &mut Ide, _: NoArgs| Ok(ide.run.tests.latest().cloned().collect::<Vec<_>>()));
    register_filter_toggles(registry);
    let list = ToolSpec::new("diagnostics.list", Level::Read, "Problems from the last build plus syntax errors of open files; lines and columns are 1-based.");
    registry.add(list, |ide: &mut Ide, args: ProblemArgs| {
        let path = args.path.as_ref().map(|path| resolve_tool_path("", &super::resolve_path(ide, path)));
        let errors_only = args.severity.as_deref() == Some("error");
        let problems = ide.all_problems().into_iter().filter(|problem| path.as_ref().is_none_or(|path| problem.path == *path));
        Ok(problems.filter(|problem| !errors_only || problem.severity == Severity::Error).collect::<Vec<_>>())
    });
    let count = ToolSpec::new("diagnostics.summary", Level::Read, "Counts of errors and warnings.");
    registry.add(count, |ide: &mut Ide, _: NoArgs| {
        let problems = ide.all_problems();
        let errors = problems.iter().filter(|problem| problem.severity == Severity::Error).count();
        Ok(json!({ "errors": errors, "warnings": problems.len() - errors }))
    });
}

/// Run configurations the user writes (`.aide/run.toml`).
fn register_custom(registry: &mut Registry<Ide>) {
    let add = "Adds a run configuration to the project's .aide/run.toml and selects it. `command` is the program with its arguments; \
               optional: kind (run, build, test), cwd (relative to the project), env, build (a command run first), program (what Debug starts).";
    registry.add(ToolSpec::new("run.add_configuration", Level::Edit, add), |ide: &mut Ide, args: aide_runner::CustomConfig| {
        ide.add_run_config(args).map_err(ToolError::failed)
    });
    let prompt = "Asks for a command line and adds it as a run configuration.";
    registry.add(ToolSpec::new("run.add_configuration_prompt", Level::Edit, prompt).command("Add Run Configuration..."), |ide: &mut Ide, _: NoArgs| {
        crate::commands::open_popup(ide, crate::popup::PopupMode::AddRunConfig);
        Ok(())
    });
    let file = "Opens the project's .aide/run.toml (creating it with an explanation of the format); saving it reloads the configurations.";
    registry.add(ToolSpec::new("run.edit_configurations_file", Level::Edit, file).command("Open Run Configurations File"), |ide: &mut Ide, args: ScopeArgs| {
        ide.edit_run_configs(args.scope.unwrap_or_default()).map_err(ToolError::failed)
    });
    let shared = "Like run.add_configuration, but kept in AIDE's user folder for all projects; a project's configuration of the same name is used instead.";
    registry.add(ToolSpec::new("run.add_shared_configuration", Level::Edit, shared), |ide: &mut Ide, args: aide_runner::CustomConfig| {
        ide.add_run_config_in(Scope::All, args).map_err(ToolError::failed)
    });
    register_dialog(registry);
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ScopeArgs {
    /// `project` (default): .aide/run.toml of the project; `all`: run.toml of the user folder, for all projects.
    scope: Option<Scope>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct DialogArgs {
    /// A saved configuration to show; without it, the form for a new one.
    name: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct UpdateArgs {
    /// The saved configuration to change.
    name: String,
    /// What it becomes (see run.add_configuration).
    configuration: aide_runner::CustomConfig,
    /// Where it is saved: `project` (default) or `all`.
    scope: Option<Scope>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct RemoveArgs {
    /// The saved configuration to delete.
    name: String,
    /// Where it is saved: `project` (default) or `all`.
    scope: Option<Scope>,
}

/// The Run Configurations dialog, and changing saved configurations.
fn register_dialog(registry: &mut Registry<Ide>) {
    let dialog = "Opens the Run Configurations dialog: a form per kind of configuration (Cargo, Go, CMake, Make, any command), the kinds for the \
                  project's languages first, fields that list what the project has (packages, targets, folders), a choice between this project and \
                  all projects, and the saved configurations to change or delete. See form.state for what it shows.";
    registry.add(ToolSpec::new("run.edit_configurations", Level::Edit, dialog).command("Edit Run Configurations..."), |ide: &mut Ide, args: DialogArgs| {
        ide.open_run_form(args.name.as_deref()).map_err(ToolError::failed)
    });
    let update = "Replaces a saved configuration (it may get a new name) and selects it.";
    registry.add(ToolSpec::new("run.update_configuration", Level::Edit, update), |ide: &mut Ide, args: UpdateArgs| {
        let saved = (args.scope.unwrap_or_default(), args.name.as_str());
        ide.replace_run_config(saved, Some(args.configuration)).map(Option::unwrap_or_default).map_err(ToolError::failed)
    });
    let remove = "Deletes a saved configuration.";
    registry.add(ToolSpec::new("run.remove_configuration", Level::Edit, remove), |ide: &mut Ide, args: RemoveArgs| {
        ide.replace_run_config((args.scope.unwrap_or_default(), &args.name), None).map(|_| ()).map_err(ToolError::failed)
    });
}
