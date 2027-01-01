//! Commands and tools of the list of tests in the Run window.

use crate::ide::Ide;
use crate::run::Location;
use crate::test_list::Show;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct NameArgs {
    /// Name of a test of the last run, as `test.results` has it, or only its own name.
    name: String,
}

pub fn register(registry: &mut Registry<Ide>) {
    register_list(registry);
    register_selected(registry);
    register_named(registry);
}

fn register_list(registry: &mut Registry<Ide>) {
    let show = "Gives the keyboard to the list of tests in the Run window: arrows select a test and show its output, Enter opens it, Tab goes to the output.";
    registry.add(ToolSpec::new("test.show_list", Level::Edit, show).command("Show Test Results"), |ide: &mut Ide, _: NoArgs| {
        if !ide.shows_tests() {
            return Err(ToolError::failed("the last run told of no tests"));
        }

        ide.dock.show("run");
        ide.enter_tests();
        Ok(())
    });
    let only = "Lists only the tests that failed, or all of them again; returns whether it is now on.";
    registry.add(ToolSpec::new("test.toggle_failed_only", Level::Edit, only).command("Tests: Show Failed Only"), |ide: &mut Ide, _: NoArgs| {
        Ok(ide.toggle_failed_only())
    });

    for (name, title, forward) in [("test.next_failed", "Next Failed Test", true), ("test.previous_failed", "Previous Failed Test", false)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: selects it in the list and shows where it failed.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| ide.go_to_failed(forward).map_err(ToolError::failed));
    }
}

/// What acts on the test selected in the list.
fn register_selected(registry: &mut Registry<Ide>) {
    let run = "Runs the test selected in the list again, or those of the selected group. The list keeps the others.";
    registry.add(ToolSpec::new("test.run_selected", Level::Execute, run).command("Run Selected Test Again"), |ide: &mut Ide, _: NoArgs| {
        ide.run_selected_tests().map_err(ToolError::failed)
    });
    let open = "Opens the function of the test selected in the list.";
    registry.add(ToolSpec::new("test.open_selected", Level::Edit, open).command("Go to Selected Test"), |ide: &mut Ide, _: NoArgs| {
        let at = ide.selected_test().ok_or_else(|| ToolError::failed("no test is selected"))?;
        ide.find_test(at, Show::Open).map(|_| ()).map_err(ToolError::failed)
    });
    let failure = "Opens the line on which the test selected in the list failed.";
    registry.add(ToolSpec::new("test.open_failure", Level::Edit, failure).command("Go to Failure of Selected Test"), |ide: &mut Ide, _: NoArgs| {
        let place = ide.selected_test().and_then(|at| ide.failure_place(at));
        let place = place.ok_or_else(|| ToolError::failed("the output names no line of the project for this test"))?;
        ide.open_location(&place).map_err(ToolError::failed)
    });
    let copy = "Copies the full name of the test selected in the list.";
    registry.add(ToolSpec::new("test.copy_name", Level::Edit, copy).command("Copy Name of Selected Test"), |ide: &mut Ide, _: NoArgs| {
        ide.copy_test_name().map_err(ToolError::failed)
    });
}

fn place_of(ide: &Ide, args: &NameArgs) -> Result<usize, ToolError> {
    ide.run.tests.called(&args.name).ok_or_else(|| ToolError::failed(format!("the last test run had no test `{}`; see test.results", args.name)))
}

/// The same for agents, by name.
fn register_named(registry: &mut Registry<Ide>) {
    let open = "Opens a test of the last run in the editor and returns where it is: the line on which it failed if its output names one, else its function.";
    registry.add_outcome(ToolSpec::new("test.open", Level::Edit, open), |ide: &mut Ide, args: NameArgs| {
        let at = place_of(ide, &args)?;
        ide.reveal_test(at);

        if let Some(place) = ide.failure_place(at) {
            ide.open_location(&place).map_err(ToolError::failed)?;
            return Ok(Outcome::Done(json!(place)));
        }

        let number = ide.find_test(at, Show::Open).map_err(ToolError::failed)?;
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            let (found, place) = ide.run.found.as_ref()?;

            if *found < number {
                return None;
            }

            let place: Result<Location, String> = if *found == number { place.clone() } else { Err("another test was looked for".into()) };
            Some(place.map(|place| json!(place)).map_err(ToolError::failed))
        })))
    });
    let output = "What the output of the last run says about one test: how it failed, or the line with its result.";
    registry.add(ToolSpec::new("test.output", Level::Read, output), |ide: &mut Ide, args: NameArgs| {
        let at = place_of(ide, &args)?;
        let lines = ide.test_output(at).ok_or_else(|| ToolError::failed("the output of the last run does not name this test"))?;
        Ok(ide.run.output[lines].iter().map(|line| line.text.clone()).collect::<Vec<_>>())
    });
}
