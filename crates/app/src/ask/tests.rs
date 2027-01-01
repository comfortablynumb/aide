use super::*;
use crate::debug::test_support::paused;
use crate::run::{ExitInfo, Location, OutputLine};
use crate::services::{test_services_with, ManualClock};
use aide_editor::EditorAction;
use aide_process::{MockProcessHost, MockPty, MockRun};
use aide_runner::{Problem, Stream, TestOutcome, TestResult, TestTool};
use aide_workspace::MemoryFs;
use std::sync::{Arc, Mutex};

const CODE: &str = "use std::fmt;\n\nfn half(n: u32) -> u32 {\n    n / 2\n}\n\nfn main() {\n    println!(\"{}\", half(3));\n}\n";

fn ide_with(host: MockProcessHost) -> Ide {
    let fs = MemoryFs::new().with_file("/w/src/main.rs", CODE).with_file("/lib/std.rs", "secret\n");
    let mut ide = Ide::new(test_services_with(fs, host));
    ide.open_folder("/w").unwrap();
    ide.open_file("/w/src/main.rs").unwrap();
    ide
}

fn ide() -> Ide {
    ide_with(MockProcessHost::new())
}

fn select(ide: &mut Ide, from: usize, to: usize) {
    ide.edit(EditorAction::SetCursor { offset: from, extend: false });
    ide.edit(EditorAction::SetCursor { offset: to, extend: true });
}

fn problem(line: usize, severity: Severity, message: &str) -> Problem {
    Problem { severity, message: message.into(), path: "/w/src/main.rs".into(), line, column: 1, source: "rustc".into() }
}

fn command(ide: &mut Ide, name: &str) -> Result<(), String> {
    ide.run_command(name, serde_json::Value::Null).map(|_| ()).map_err(|error| error.to_string())
}

#[test]
fn asks_about_the_function_around_the_caret() {
    let mut ide = ide();
    ide.caret_to_line(3);
    command(&mut ide, "agent.explain_code").unwrap();
    let expected = format!("`src/main.rs`, lines 3-5:\n\n```rust\nfn half(n: u32) -> u32 {{\n    n / 2\n}}\n```\n\n{EXPLAIN}");
    assert_eq!(ide.agent.input.as_str(), expected);
    assert_eq!(ide.agent.input.caret(), expected.len());
    assert!(ide.agent.page.shown && ide.focus == Focus::Panel("agent".into()));
    assert!(ide.agent.transcript.is_empty(), "nothing is sent");
}

#[test]
fn asks_about_the_selected_lines_and_the_part_of_one() {
    let mut ide = ide();
    let start = CODE.find("fn half").unwrap();
    select(&mut ide, start, CODE.find("}\n").unwrap() + 1);
    assert!(ide.code_asked_about().unwrap().describe().contains("lines 3-5"));
    select(&mut ide, start, CODE.find("    n / 2").unwrap());
    assert_eq!(ide.code_asked_about().unwrap().place(), "src/main.rs, line 3", "the line the selection only reaches is left out");
    let half = CODE.find("half(3)").unwrap();
    select(&mut ide, half, half + 7);
    assert!(ide.code_asked_about().unwrap().describe().ends_with("Selected in it: ```\nhalf(3)\n```"));
    ide.edit(EditorAction::Insert("x".into()));
    assert!(ide.code_asked_about().unwrap().describe().contains("not saved yet"));
}

#[test]
fn a_question_goes_behind_what_was_typed() {
    let mut ide = ide();
    ide.agent.input = "Hello\n".into();
    ide.ask_about_code("why?").unwrap();
    assert!(ide.agent.input.starts_with("Hello\n\n`src/main.rs`, line 1:") && ide.agent.input.ends_with("\n\nwhy?"));
    let both = ide.agent.input.to_string();
    ide.ask_about_code("how?").unwrap();
    assert!(ide.agent.input.ends_with("\n\nhow?") && ide.agent.input.len() == both.len() - "Hello\n\n".len(), "one that was not touched is replaced");
}

#[test]
fn the_list_offers_questions_and_takes_ones_own() {
    let mut ide = ide();
    command(&mut ide, "agent.ask").unwrap();
    let labels = |ide: &Ide, query: &str| ide.ask_items(Subject::Code, query).into_iter().map(|item| item.label).collect::<Vec<_>>();
    assert_eq!(ide.popup.as_ref().unwrap().items.len(), QUESTIONS.len());
    assert_eq!(labels(&ide, "Tests"), ["Write Tests for This Code", "Tests"]);
    assert_eq!(labels(&ide, " is it fast? "), ["is it fast?"]);
    ide.popup.as_mut().unwrap().query = "is it fast?".into();
    crate::commands::refresh_popup(&mut ide);
    ide.choose_popup_item();
    assert!(ide.agent.input.ends_with("\n\nis it fast?"));
    assert_eq!(ide.focus, Focus::Panel("agent".into()));
}

#[test]
fn a_problem_is_offered_at_its_line_and_in_the_window() {
    let mut ide = ide();
    ide.run.problems = vec![problem(4, Severity::Error, "no such name"), problem(8, Severity::Warning, "unused")];
    assert!(ide.ask_to_fix_problem().is_err(), "the caret is on another line");
    ide.caret_to_line(3);
    assert_eq!(ide.quick_fix_items("").last().unwrap().label, "Fix with Agent");
    command(&mut ide, FIX).unwrap();
    assert!(
        ide.agent.input.starts_with("- `src/main.rs`, line 4, error: no such name [rustc]\n\n`src/main.rs` around line 4 (lines 1-10):"),
        "{}",
        &*ide.agent.input
    );
    assert!(ide.agent.input.ends_with("Fix this problem."));
    ide.agent.input.clear();
    ide.focus = Focus::Panel("problems".into());
    assert!(ide.ask_agent_here().is_err(), "no row is selected");
    ide.panels.entry("problems".into()).or_default().selected = Some(2);
    ide.ask_agent_here().unwrap();
    assert!(ide.agent.input.contains("unused") && !ide.agent.input.contains("no such name"));
    assert_eq!(ide.problems_in_rows(0..=0).len(), 2, "the row of the file stands for all of them");
}

fn line(stream: Stream, text: &str, path: Option<&str>) -> OutputLine {
    OutputLine { stream, text: text.into(), location: path.map(|path| Location { path: path.into(), line: 1, column: 1 }) }
}

#[test]
fn a_failed_run_is_told_with_its_output_and_the_code_it_names() {
    let mut ide = ide();
    assert_eq!(ide.ask_about_run().unwrap_err(), "nothing has run yet");
    ide.run.output = vec![
        line(Stream::Info, "> cargo test", None),
        line(Stream::Stdout, "test halves ... FAILED", None),
        line(Stream::Stderr, "panicked at src/main.rs:1", Some("/w/src/main.rs")),
        line(Stream::Stderr, "at /lib/std.rs:1", Some("/lib/std.rs")),
        line(Stream::Info, "Process failed with exit code 101", None),
    ];
    ide.run.tests.add(TestResult::new(TestTool::Cargo, "halves", TestOutcome::Failed));
    ide.run.last_exit = Some(ExitInfo { code: Some(101), stopped: false });
    ide.focus = Focus::Panel("run".into());
    command(&mut ide, "agent.ask").unwrap();
    let asked = ide.agent.input.take();
    assert!(asked.starts_with("`cargo test` failed with exit code 101.\n\nTests that failed:\n- halves\n\nOutput:\n\n```\ntest halves"), "{asked}");
    assert!(asked.contains("`src/main.rs` around line 1") && !asked.contains("secret"), "{asked}");
    assert!(asked.ends_with(RUN_FAILED));
    ide.run.last_exit = Some(ExitInfo { code: Some(0), stopped: false });
    ide.ask_about_run().unwrap();
    assert!(!ide.run.has_failed() && ide.agent.input.ends_with("\n\n"), "the question is left to the user");
}

#[test]
fn a_paused_program_is_told_with_its_stack_and_values() {
    let mut ide = paused();
    ide.focus = Focus::Panel("debug".into());
    command(&mut ide, "agent.ask").unwrap();
    let asked = ide.agent.input.take();
    assert!(asked.starts_with("The program is paused in the debugger (breakpoint"), "{asked}");
    assert!(asked.contains("main (") && asked.contains("point: struct point = {...}") && !asked.contains("Registers"), "{asked}");
    assert!(asked.ends_with(PAUSED));
    ide.debug.stop.as_mut().unwrap().reason = "exception".into();
    ide.ask_about_stop().unwrap();
    assert!(ide.agent.input.ends_with(CRASHED));
    ide.debug.stop = None;
    assert!(ide.ask_about_stop().is_err());
}

type Ptys = Arc<Mutex<Vec<Arc<MockPty>>>>;

fn terminal_ide(drawn: &str) -> (Ide, Ptys, Arc<ManualClock>) {
    let host = MockProcessHost::new().installed("claude").on("/usr/bin/claude", MockRun::ok(drawn));
    let ptys = host.ptys.clone();
    let mut ide = ide_with(host);
    let clock = Arc::new(ManualClock::default());
    ide.services.clock = clock.clone();
    ide.settings.project.agent.command = Some(vec!["claude".into()]);
    ide.settings.project.agent.terminal = Some(true);
    (ide, ptys, clock)
}

fn typed(ptys: &Ptys) -> String {
    ptys.lock().unwrap().last().unwrap().typed()
}

#[test]
fn a_program_in_the_terminal_is_started_and_given_the_question_once_it_is_ready() {
    let (mut ide, ptys, clock) = terminal_ide("");
    ide.ask_about_code("why?").unwrap();
    assert!(ide.agent.is_running() && ide.agent.input.is_empty());
    clock.advance_ms(QUIET_MS * 2);
    ide.give_waiting_question(true).unwrap();
    assert_eq!((typed(&ptys).as_str(), ide.question_wait()), ("", None), "it did not ask for marked pastes yet");
    ide.agent.term.session.as_mut().unwrap().feed(b"\x1b[?2004h> ");
    ide.agent.term.wrote_ms = ide.services.clock.now_ms();
    ide.give_waiting_question(true).unwrap();
    assert_eq!((typed(&ptys).as_str(), ide.question_wait()), ("", Some(QUIET_MS)));
    clock.advance_ms(QUIET_MS);
    ide.give_waiting_question(true).unwrap();
    let asked = typed(&ptys);
    assert!(asked.starts_with("\x1b[200~`src/main.rs`") && asked.ends_with("why?\x1b[201~"), "{asked}: pasted, not sent");
    ide.ask_about_code("and?").unwrap();
    assert!(typed(&ptys).ends_with("and?\x1b[201~"), "a running program gets it at once");
    assert_eq!(ide.agent.term.waiting, None);
}

#[test]
fn a_question_the_program_never_took_comes_back() {
    let (mut ide, _, _) = terminal_ide("");
    ide.ask_about_code("why?").unwrap();
    ide.stop_agent();
    assert!(ide.agent.input.ends_with("why?") && ide.agent.term.waiting.is_none());
}
