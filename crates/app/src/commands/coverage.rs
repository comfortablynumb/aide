use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::json;

const RUN_TIMEOUT_MS: u64 = 300_000;

#[derive(Deserialize, JsonSchema)]
struct LoadArgs {
    /// An lcov tracefile or a Go cover profile; without it the usual names
    /// (lcov.info, coverage/lcov.info, target/lcov.info, coverage.out) are tried.
    path: Option<String>,
}

fn summary(ide: &Ide, line: &str) -> serde_json::Value {
    json!({ "summary": line, "files": ide.coverage_summary() })
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset(
        "coverage",
        "Line coverage of tests: run Go, Rust or CMake tests with coverage or load an lcov report; lines are marked in the editor gutter.",
    );
    let run = ToolSpec::new(
        "coverage.run",
        Level::Execute,
        "Runs the tests of the Go module, Cargo workspace or CMake project with coverage, waits, and returns covered/total lines per file.",
    )
    .command("Run Tests with Coverage");
    registry.add_outcome(run, |ide: &mut Ide, _: NoArgs| {
        let runs = ide.coverage.runs;
        ide.run_coverage().map_err(ToolError::failed)?;
        let deadline = ide.services.clock.now_ms() + RUN_TIMEOUT_MS;
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            if ide.coverage.runs == runs {
                return (ide.services.clock.now_ms() > deadline).then(|| Err(ToolError::failed("the coverage run timed out")));
            }

            let last = ide.coverage.last.clone().unwrap_or_else(|| Err("no result".to_string()));
            Some(last.map(|line| summary(ide, &line)).map_err(ToolError::failed))
        })))
    });
    let load =
        ToolSpec::new("coverage.load", Level::Read, "Loads an lcov tracefile or Go cover profile made by another tool and marks its lines in the editor.")
            .command("Load Coverage Report");
    registry.add(load, |ide: &mut Ide, args: LoadArgs| {
        let line = match &args.path {
            Some(path) => ide.load_coverage(path),
            None => ide.load_known_coverage(),
        };
        ide.set_status(line.clone().unwrap_or_else(|error| error));
        line.map(|line| summary(ide, &line)).map_err(ToolError::failed)
    });
    let files = ToolSpec::new("coverage.summary", Level::Read, "Covered and measured lines per file of the loaded coverage report.");
    registry.add(files, |ide: &mut Ide, _: NoArgs| Ok(ide.coverage_summary()));
    let clear = ToolSpec::new("coverage.clear", Level::Edit, "Removes the coverage marks from the editors.").command("Hide Coverage");
    registry.add(clear, |ide: &mut Ide, _: NoArgs| {
        ide.coverage.report = None;
        ide.request_redraw();
        Ok(())
    });
}
