//! What a question for the agent is about: the code at the caret,
//! problems, the last run, or the place where the program is paused.

use super::text::{fenced, lines_label, lines_of, paragraphs, tail};
use crate::debug::{TreeKind, VarRow};
use crate::ide::Ide;
use crate::run::{ExitInfo, Location};
use crate::util::truncate;
use aide_editor::{Document, Outline};
use aide_runner::{Problem, Severity, Stream, TestOutcome};
use aide_text::{Rope, RopeExt};
use aide_workspace::relative_to;
use std::ops::RangeInclusive;

/// Lines shown before and after a line something is about.
const AROUND: usize = 8;
const MOST_PROBLEMS: usize = 10;
const MOST_PLACES: usize = 3;
const MOST_OUTPUT: usize = 100;
const MOST_FRAMES: usize = 20;
const MOST_VARIABLES: usize = 60;
const MOST_CONSOLE: usize = 15;
const VALUE_CHARS: usize = 200;

/// The code a question is about.
pub(super) struct Code {
    /// As shown: relative to the project.
    pub path: String,
    /// 1-based.
    pub lines: RangeInclusive<usize>,
    language: String,
    unsaved: bool,
    text: Option<String>,
    /// The part of a single line that is selected.
    part: Option<String>,
}

impl Code {
    pub fn place(&self) -> String {
        format!("{}, {}", self.path, lines_label(&self.lines))
    }

    pub fn describe(&self) -> String {
        let unsaved = if self.unsaved { ", with changes that are not saved yet" } else { "" };
        let place = format!("`{}`, {}{unsaved}", self.path, lines_label(&self.lines));
        let part = self.part.as_ref().map(|part| format!("Selected in it: {}", fenced("", part))).unwrap_or_default();

        match &self.text {
            Some(text) => paragraphs([format!("{place}:"), fenced(&self.language, text), part]),
            None => format!("{place} (too long to show here)."),
        }
    }
}

/// The innermost function around a 0-based line, else the innermost
/// named block, else the line itself; 1-based.
fn block_around(document: &Document, line: usize) -> RangeInclusive<usize> {
    let scopes = Outline::new(document).around(document, line);
    let innermost = |wanted: &dyn Fn(&str) -> bool| scopes.iter().rev().find(|scope| wanted(scope.kind));
    let scope = innermost(&|kind| kind == "function").or_else(|| innermost(&|kind| kind != "block"));
    scope.map_or(line + 1..=line + 1, |scope| scope.line + 1..=scope.end + 1)
}

/// The variables as the Debug tool window shows them; scopes that are
/// closed there are left out.
fn variables_text(rows: &[VarRow], scopes: bool) -> String {
    let shown = rows.iter().filter(|row| !scopes || row.depth > 0 || row.expanded);
    let line = |row: &VarRow| {
        let variable = &row.variable;
        let kind = if variable.type_name.is_empty() { String::new() } else { format!(": {}", variable.type_name) };
        let value = if variable.value.is_empty() { String::new() } else { format!(" = {}", truncate(&variable.value, VALUE_CHARS)) };
        format!("{}{}{kind}{value}", "  ".repeat(row.depth), variable.name)
    };
    shown.take(MOST_VARIABLES).map(line).collect::<Vec<_>>().join("\n")
}

/// A title over a block of text; nothing when there is no text.
fn titled(title: &str, text: &str) -> String {
    let block = if text.is_empty() { String::new() } else { format!("\n{}", fenced("", text)) };
    listed(title, &block)
}

fn listed(title: &str, list: &str) -> String {
    let title = if list.is_empty() { "" } else { title };
    format!("{title}{}{list}", if list.is_empty() { "" } else { "\n" })
}

fn exit_text(exit: Option<ExitInfo>) -> String {
    match exit {
        None => "is still running".to_string(),
        Some(ExitInfo { stopped: true, .. }) => "was stopped".to_string(),
        Some(ExitInfo { code: Some(0), .. }) => "ended without an error".to_string(),
        Some(ExitInfo { code: Some(code), .. }) => format!("failed with exit code {code}"),
        Some(ExitInfo { code: None, .. }) => "failed without an exit code".to_string(),
    }
}

impl Ide {
    pub(super) fn shown_path(&self, path: &str) -> String {
        relative_to(path, self.workspace.as_ref().map_or("", |workspace| workspace.root.as_str())).to_string()
    }

    /// The selected lines, or the function around the caret.
    pub(super) fn code_asked_about(&self) -> Result<Code, String> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view()).ok_or("open a file first")?;
        let (rope, selection) = (document.rope(), view.selections.primary());
        let (start, end) = (rope.offset_to_point(selection.start()), rope.offset_to_point(selection.end()));
        // A selection up to the start of a line leaves that line out.
        let last = if end.line > start.line && end.column == 0 { end.line - 1 } else { end.line };
        let lines = if selection.start() == selection.end() { block_around(document, start.line) } else { start.line + 1..=last + 1 };
        let picked = (start.line == end.line).then(|| rope.line_window(start.line, start.column, (end.column - start.column).min(VALUE_CHARS)));
        let whole = rope.line_prefix(start.line, VALUE_CHARS);
        Ok(Code {
            path: document.path.as_ref().map_or_else(|| "a new file".to_string(), |path| self.shown_path(path)),
            language: document.language.clone().unwrap_or_default(),
            unsaved: document.path.is_none() || document.buffer().is_dirty(),
            text: lines_of(rope, &lines),
            part: picked.filter(|part| !part.is_empty() && part.trim() != whole.trim()),
            lines,
        })
    }

    /// The problems of the caret's line.
    pub(super) fn problems_at_caret(&self) -> Vec<Problem> {
        let line = self.caret_line() + 1;
        let path = self.editors.active_document().and_then(|document| document.path.clone());
        let here = |problem: &Problem| Some(&problem.path) == path.as_ref() && problem.line == line && problem.severity != Severity::Hint;
        crate::problems::ordered(self.all_problems().into_iter().filter(here).collect())
    }

    pub(super) fn problems_text(&self, problems: &[Problem]) -> String {
        let places = problems.iter().map(|problem| Location { path: problem.path.clone(), line: problem.line, column: problem.column });
        paragraphs([self.problem_list(problems), self.code_at(places.collect())])
    }

    fn problem_list(&self, problems: &[Problem]) -> String {
        let line = |problem: &Problem| {
            let kind = format!("{:?}", problem.severity).to_lowercase();
            format!("- `{}`, line {}, {kind}: {} [{}]", self.shown_path(&problem.path), problem.line, problem.message, problem.source)
        };
        let more = problems.len().saturating_sub(MOST_PROBLEMS);
        let more = (more > 0).then(|| format!("- and {more} more"));
        problems.iter().take(MOST_PROBLEMS).map(line).chain(more).collect::<Vec<_>>().join("\n")
    }

    /// The code around the first few of `places` that are in the project.
    pub(super) fn code_at(&self, places: Vec<Location>) -> String {
        let mut shown: Vec<Location> = Vec::new();

        for place in places {
            let near = |other: &Location| other.path == place.path && other.line.abs_diff(place.line) <= AROUND;

            if shown.len() < MOST_PLACES && self.workspace_path(&place.path).is_ok() && !shown.iter().any(near) {
                shown.push(place);
            }
        }

        paragraphs(shown.iter().filter_map(|place| self.code_around(place)))
    }

    fn code_around(&self, place: &Location) -> Option<String> {
        let read = || self.services.fs.read_to_string(&place.path).ok().map(|text| Rope::from_str(&text));
        let rope = self.rope_of(&place.path).cloned().or_else(read)?;

        if place.line == 0 || place.line > rope.line_count() {
            return None;
        }

        let lines = place.line.saturating_sub(AROUND).max(1)..=(place.line + AROUND).min(rope.line_count());
        let title = format!("`{}` around line {} ({}):", self.shown_path(&place.path), place.line, lines_label(&lines));
        Some(paragraphs([title, fenced("", &lines_of(&rope, &lines)?)]))
    }

    /// What the last run did: its commands, how it ended, the tests that
    /// failed, its output and the code that names.
    pub(super) fn run_text(&self) -> Result<String, String> {
        let run = &self.run;

        if run.output.is_empty() {
            return Err("nothing has run yet".to_string());
        }

        let commands: Vec<String> = run
            .output
            .iter()
            .filter(|line| line.stream == Stream::Info)
            .filter_map(|line| line.text.strip_prefix("> "))
            .map(|command| format!("`{command}`"))
            .collect();
        let what = if commands.is_empty() { "The program".to_string() } else { commands.join(", then ") };
        let exit = run.last_exit.filter(|_| run.running.is_none());
        let failed: Vec<String> = run.tests.latest().filter(|test| test.outcome == TestOutcome::Failed).map(|test| format!("- {}", test.name)).collect();
        let errors: Vec<Problem> = run.problems.iter().filter(|problem| problem.severity == Severity::Error).cloned().collect();
        let output = run.output.iter().filter(|line| line.stream != Stream::Info).map(|line| line.text.as_str());
        Ok(paragraphs([
            format!("{what} {}.", exit_text(exit)),
            listed("Tests that failed:", &failed.join("\n")),
            listed("Errors:", &self.problem_list(&errors)),
            titled("Output:", &tail(output, MOST_OUTPUT)),
            self.code_at(self.places_of_run(&errors)),
        ]))
    }

    /// Where the errors are, then the lines a crash or a failed test names.
    fn places_of_run(&self, errors: &[Problem]) -> Vec<Location> {
        let at = |problem: &Problem| Location { path: problem.path.clone(), line: problem.line, column: problem.column };
        let known: Vec<Location> = self.run.problems.iter().map(at).collect();
        let named = self.run.output.iter().filter_map(|line| line.location.clone()).filter(|place| !known.contains(place));
        errors.iter().map(at).chain(named).collect()
    }

    /// Where the program is paused: the reason, the stack, the values.
    pub(super) fn stop_text(&self) -> Result<String, String> {
        let debug = &self.debug;
        let stop = debug.stop.as_ref().ok_or("the program is not paused in the debugger")?;

        if !debug.is_settled() {
            return Err("the variables are still being read; try again in a moment".to_string());
        }

        let detail = if stop.description.is_empty() || stop.description == stop.reason { String::new() } else { format!(": {}", stop.description) };
        let frame = debug.current_frame().map_or("the selected frame", |frame| frame.name.as_str());
        let stack = self.debug_stack_text();
        let root = self.workspace.as_ref().map(|workspace| format!("({}/", workspace.root)).unwrap_or_default();
        let stack = if root.is_empty() { stack } else { stack.replace(&root, "(") };
        let stack: Vec<&str> = stack.lines().take(MOST_FRAMES).collect();
        Ok(paragraphs([
            format!("The program is paused in the debugger ({}{detail}).", stop.reason),
            titled("Call stack, the innermost first:", &stack.join("\n")),
            titled(&format!("Variables in `{frame}`:"), &variables_text(debug.rows_of(TreeKind::Variables), true)),
            titled("Watches:", &variables_text(debug.rows_of(TreeKind::Watches), false)),
            titled("The end of the console:", &tail(debug.console.iter().map(String::as_str), MOST_CONSOLE)),
            self.code_at(debug.execution_point().into_iter().collect()),
        ]))
    }
}
