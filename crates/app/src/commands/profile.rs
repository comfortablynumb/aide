//! Profiling a run configuration, and what the profile says.

use crate::ide::Ide;
use crate::profile::ProfileView;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const TIMEOUT_MS: u64 = 600_000;
/// Functions in a report that asks for no number.
const REPORTED: usize = 30;

type Action = fn(&mut Ide);

/// What the page offers.
const PAGE: [(&str, &str, Action); 6] = [
    ("profile.show_flame_graph", "Profile: Show Flame Graph", |ide| ide.set_profile_view(ProfileView::Flame)),
    ("profile.show_functions", "Profile: Show Functions", |ide| ide.set_profile_view(ProfileView::Functions)),
    ("profile.zoom_out", "Profile: Zoom Out", Ide::zoom_profile_out),
    ("profile.open_source", "Profile: Open Source of Selected Function", Ide::open_profile_source),
    ("profile.focus", "Profile: Show the Page", Ide::focus_profile),
    ("profile.close", "Profile: Close", Ide::close_profile),
];

#[derive(Deserialize, JsonSchema)]
struct RunArgs {
    /// A run configuration by name; the selected one by default.
    configuration: Option<String>,
    /// How long to wait for the program to end, in milliseconds; it is stopped then, and what was seen until then is reported.
    stop_after_ms: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
struct ReportArgs {
    /// How many functions to list.
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct ZoomArgs {
    /// The name of a function as the report gives it.
    function: String,
}

/// The functions that took longest themselves, times in milliseconds.
fn report(ide: &Ide, limit: usize) -> Result<Value, ToolError> {
    let profiled = ide.profile.page.profiled.as_ref().ok_or_else(|| ToolError::failed("nothing was profiled yet"))?;
    let round = |micros: u64| micros as f64 / 1000.0;
    let functions: Vec<Value> = profiled
        .hot
        .iter()
        .take(limit)
        .map(|hot| {
            let function = &profiled.profile.functions[hot.function];
            json!({ "name": function.name, "file": function.file, "line": function.line, "own_ms": round(hot.own), "total_ms": round(hot.total) })
        })
        .collect();
    Ok(json!({ "configuration": profiled.name, "total_ms": round(profiled.profile.total()), "functions": functions }))
}

fn register_run(registry: &mut Registry<Ide>) {
    let run = "Builds and runs a configuration while its functions are measured, waits until it ended, shows the flame graph and returns the functions that \
               took longest. Go programs use Go's own profiler; Rust programs are built with optimizations into target/profiling.";
    registry.add_outcome(ToolSpec::new("profile.run", Level::Execute, run), |ide: &mut Ide, args: RunArgs| {
        ide.start_profile(args.configuration.as_deref()).map_err(ToolError::failed)?;
        let (number, began) = (ide.profile.runs, ide.services.clock.now_ms());
        let stop_after = args.stop_after_ms.unwrap_or(TIMEOUT_MS);
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            if ide.profile.done >= number {
                return Some(ide.profile.error.clone().map_or_else(|| report(ide, REPORTED), |error| Err(ToolError::failed(error))));
            }

            if ide.services.clock.now_ms().saturating_sub(began) > stop_after {
                ide.stop_run();
            }

            None
        })))
    });
    let start = ToolSpec::new("profile.start", Level::Execute, "Runs the selected configuration and shows where its time goes, as a flame graph.");
    registry.add(start.command("Profile"), |ide: &mut Ide, _: NoArgs| ide.start_profile(None).map_err(ToolError::failed));
    let file = ToolSpec::new("profile.current_file", Level::Execute, "Profiles the program whose entry point is nearest above the caret, or the open file.");
    registry.add(file.command("Profile Current File"), |ide: &mut Ide, _: NoArgs| {
        let config = super::current_file_config(ide).map_err(ToolError::failed)?;
        ide.profile_config(config).map_err(ToolError::failed)
    });
    let again = ToolSpec::new("profile.again", Level::Execute, "Profiles the configuration that was profiled last once more.");
    registry.add(again.command("Profile: Run Again"), |ide: &mut Ide, _: NoArgs| ide.profile_again().map_err(ToolError::failed));
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("profile", "Where a program spends its time: run it under a profiler, look at the flame graph.");
    register_run(registry);
    let spec = ToolSpec::new("profile.report", Level::Read, "The functions of the last profile, the one that took longest itself first.");
    registry.add(spec, |ide: &mut Ide, args: ReportArgs| report(ide, args.limit.unwrap_or(REPORTED)));
    let zoom = ToolSpec::new("profile.zoom", Level::Edit, "Makes a function as wide as the flame graph, where it took longest.");
    registry.add(zoom, |ide: &mut Ide, args: ZoomArgs| ide.zoom_profile_to(&args.function).map_err(ToolError::failed));

    for (name, title, run) in PAGE {
        registry.add(ToolSpec::new(name, Level::Edit, format!("{title}.")).command(title), move |ide: &mut Ide, _: NoArgs| {
            run(ide);
            Ok(())
        });
    }
}
