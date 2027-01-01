use super::{TestList, TestRow};
use crate::ide::{Focus, Ide};
use crate::run::tests::run_to_end;
use crate::run::Location;
use crate::services::test_services_with;
use crate::target::Target;
use crate::test_ui::{call, click, middle, painted, press};
use aide_process::{MockProcessHost, MockRun};
use aide_runner::{Action, RunConfig, TestOutcome, TestResult, TestTool, Toolchain};
use aide_ui::{InputEvent, Key, Point};
use aide_workspace::MemoryFs;
use serde_json::{json, Value};

const MANIFEST: &str = "[package]\nname = \"app\"\n";
const LIB: &str = "mod a;\n\nfn adds() {}\n";
const A: &str = "#[test]\nfn adds() {\n    assert!(true);\n}\n\n#[test]\nfn fails() {\n    assert!(false);\n}\n";
/// Two programs of tests, and one test that fails.
const OUTPUT: &str =
    "     Running unittests src/lib.rs (target/debug/deps/app-0f1e2d3c4b5a6978)\nrunning 2 tests\ntest a::adds ... ok\ntest a::fails ... FAILED\n\
                      failures:\n\n---- a::fails stdout ----\nthread 'a::fails' panicked at src/a.rs:8:5:\nassertion failed: false\n\nfailures:\n    a::fails\n\
                      \x20    Running tests/all.rs (target/debug/deps/all-0f1e2d3c4b5a6978)\nrunning 1 test\ntest whole ... ok\n";

fn failing(output: &str) -> MockRun {
    MockRun { stdout: output.into(), stderr: String::new(), status: 101, lasts: false }
}

/// A project of Cargo in `/w` whose tests have run.
fn tested(host: MockProcessHost) -> Ide {
    let fs = MemoryFs::new().with_file("/w/Cargo.toml", MANIFEST).with_file("/w/src/lib.rs", LIB).with_file("/w/src/a.rs", A);
    let mut ide = Ide::new(test_services_with(fs.with_file("/w/tests/all.rs", "fn whole() {}\n"), host.on("cargo metadata", MockRun::ok("{}"))));
    ide.open_folder("/w").unwrap();
    ide.tick();
    run_all(&mut ide, CARGO);
    ide
}

const CARGO: &[&str] = &["cargo", "test"];

fn run_all(ide: &mut Ide, command: &[&str]) {
    let step = aide_process::CommandSpec::new(command[0]).args(command[1..].iter().copied()).cwd("/w");
    ide.start_config(RunConfig::new("all tests", Action::Test, Toolchain::Script).step(step));
    run_to_end(ide);
    ide.paint();
}

fn command(ide: &mut Ide, name: &str) {
    ide.run_command(name, Value::Null).unwrap_or_else(|error| panic!("{name}: {error}"));
    run_to_end(ide);
    ide.paint();
}

/// The rows of the list that is painted: `test a::adds (passed)`.
fn rows(ide: &Ide) -> Vec<String> {
    painted(ide, "test")
}

fn place(path: &str, line: usize, column: usize) -> Location {
    Location { path: path.into(), line, column }
}

/// Where the caret is, in which file.
fn caret(ide: &Ide) -> (String, usize) {
    (ide.editors.active_document().and_then(|document| document.path.clone()).unwrap_or_default(), ide.caret_line() + 1)
}

/// Presses the button that runs a row again, which is there while the
/// mouse is over the row.
fn click_again(ide: &mut Ide, row: usize) {
    let position = middle(ide, &Target::TestRow(row));
    ide.dispatch_input(InputEvent::MouseMove { position });
    ide.paint();
    click(ide, Target::TestAgain(row), 1);
    run_to_end(ide);
    ide.paint();
}

#[test]
fn the_tests_of_a_run_are_listed_beside_its_output() {
    let ide = tested(MockProcessHost::new().on("cargo test", failing(OUTPUT)));
    let expected = [
        "test-counts 1 failed, 2 passed",
        "test-group app (src/lib.rs) (1 failed, 1 passed)",
        "test a::adds (passed)",
        "test a::fails (failed)",
        "test-group all (tests/all.rs) (1 passed)",
    ];
    assert_eq!(rows(&ide), expected, "what went well is closed");
    let view = &ide.run.tests.view;
    assert_eq!(view.selected, Some(TestRow::Test(1)), "the first that failed");
    let output = ide.panels["run"];
    assert_eq!(ide.run.output[output.selected.unwrap()].text, "---- a::fails stdout ----");
    assert!(view.rects.output.x >= view.rects.list.right() && view.rects.list.w >= 200.0);
    assert!(ide.status.ends_with("failed with exit code 101; 1 failed, 2 passed"), "{}", ide.status);
}

#[test]
fn a_click_shows_where_a_test_is() {
    let mut ide = tested(MockProcessHost::new().on("cargo test", failing(OUTPUT)));
    click(&mut ide, Target::TestRow(2), 1);
    assert_eq!(caret(&ide), ("/w/src/a.rs".into(), 8), "the line on which it failed");
    assert!(ide.in_tests(), "the list keeps the keyboard");
    click(&mut ide, Target::TestRow(1), 1);
    assert_eq!(caret(&ide), ("/w/src/a.rs".into(), 2), "its function, and not that of the same name in the other file");
    click(&mut ide, Target::TestRow(3), 1);
    assert_eq!(rows(&ide).last().unwrap(), "test whole (passed)", "a group opens");
    click(&mut ide, Target::TestRow(4), 2);
    assert_eq!((caret(&ide), ide.focus.clone()), (("/w/tests/all.rs".into(), 1), Focus::Editor));
    command(&mut ide, "test.open_selected");
    assert_eq!(caret(&ide).0, "/w/tests/all.rs");
    assert!(ide.run_command("test.open_failure", Value::Null).is_err(), "it did not fail");
}

#[test]
fn one_test_runs_again_and_the_others_stay() {
    let host = MockProcessHost::new()
        .on("cargo test -- --exact a::fails", MockRun::ok("running 1 test\ntest a::fails ... ok\n"))
        .on("cargo test -- --exact a::adds", failing("error: could not compile\n"))
        .on("cargo test -- --exact whole", MockRun::ok(""))
        .on("cargo test", failing(OUTPUT));
    let mut ide = tested(host);
    click_again(&mut ide, 2);
    let all = ["test a::adds (passed)", "test a::fails (passed)"];
    assert_eq!(rows(&ide)[..4], ["test-counts 3 passed", "test-group app (src/lib.rs) (2 passed)", all[0], all[1]], "the group stays open");
    let told: Vec<&str> = ide.run.tests.latest().map(|test| test.name.as_str()).collect();
    assert_eq!(told, ["a::fails"], "agents only hear of the last run");
    click_again(&mut ide, 1);
    assert_eq!(ide.run.tests.get(0).unwrap().outcome, TestOutcome::Passed, "what was known stays when it could not run");
    assert!(ide.run_command("run.failed_tests", Value::Null).is_err(), "nothing failed any more");
}

#[test]
fn another_run_puts_the_list_aside() {
    let host = MockProcessHost::new()
        .on("cargo test -- --exact a::fails", failing("running 1 test\ntest a::fails ... FAILED\n"))
        .on("cargo test", failing(OUTPUT))
        .on("make", MockRun::ok("done\n"));
    let mut ide = tested(host);
    ide.start_config(RunConfig::new("make", Action::Build, Toolchain::Make).step(aide_process::CommandSpec::new("make")));
    run_to_end(&mut ide);
    ide.paint();
    assert!(rows(&ide).is_empty() && ide.run.failed_tests() == 0 && ide.run.tests.latest().next().is_none());
    assert_eq!(ide.status, "make finished; 0 problems");
    command(&mut ide, "run.failed_tests");
    assert_eq!(rows(&ide)[0], "test-counts 1 failed, 2 passed", "they can still be run again");
    run_all(&mut ide, CARGO);
    assert_eq!(ide.run.tests.latest().count(), 3);
}

#[test]
fn the_keyboard_moves_through_the_list() {
    let mut ide = tested(MockProcessHost::new().on("cargo test", failing(OUTPUT)));
    ide.focus = Focus::Panel("run".into());
    press(&mut ide, Key::Tab);
    assert!(ide.in_tests());
    press(&mut ide, Key::Left);
    assert_eq!(ide.run.tests.view.selected, Some(TestRow::Group(0)));
    press(&mut ide, Key::Left);
    assert_eq!(rows(&ide).len(), 3, "closed");
    press(&mut ide, Key::Down);
    press(&mut ide, Key::Enter);
    assert_eq!(rows(&ide)[3], "test whole (passed)");
    press(&mut ide, Key::End);
    assert_eq!(ide.selected_test_name().as_deref(), Some("whole"));
    press(&mut ide, Key::Home);
    press(&mut ide, Key::Right);
    press(&mut ide, Key::PageDown);
    press(&mut ide, Key::Up);
    press(&mut ide, Key::Up);
    press(&mut ide, Key::Enter);
    assert_eq!((caret(&ide).1, ide.focus.clone()), (8, Focus::Editor));
    command(&mut ide, "test.show_list");
    press(&mut ide, Key::Tab);
    assert!(!ide.in_tests() && ide.focus == Focus::Panel("run".into()), "then come the lines of the output");
}

#[test]
fn only_what_failed_can_be_listed() {
    let mut ide = tested(MockProcessHost::new().on("cargo test", failing(OUTPUT)));
    click(&mut ide, Target::Command("test.toggle_failed_only".into()), 1);
    assert_eq!(rows(&ide)[1..], ["test-group app (src/lib.rs) (1 failed, 1 passed)", "test a::fails (failed)"]);
    ide.run.tests.view.selected = None;
    command(&mut ide, "test.previous_failed");
    assert_eq!((ide.run.tests.view.selected, caret(&ide).1), (Some(TestRow::Test(1)), 8));
    let tip = ide.tooltip_text(&Target::TestRow(1)).unwrap();
    assert_eq!(tip, "a::fails\napp (src/lib.rs)\nFailed");
    ide.open_test_menu(Point::new(1.0, 1.0), 1);
    let labels: Vec<&str> = ide.menu.as_ref().unwrap().items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["Run Again", "Run Failed Tests", "Go to Test", "Go to Failure", "Copy Name", "Show Failed Only"]);
    ide.menu = None;
    command(&mut ide, "test.copy_name");
    assert_eq!(ide.services.clipboard.get().as_deref(), Some("a::fails"));
}

#[test]
fn files_of_go_are_found_in_their_package() {
    let output = "=== RUN   TestAdd\n    calc_test.go:5: expected 3\n--- FAIL: TestAdd (0.00s)\nFAIL\nFAIL\tx.com/tl/calc\t0.1s\n\
                  === RUN   TestAdd\n--- PASS: TestAdd (0.00s)\nok  \tx.com/tl\t0.1s\n";
    let again = "=== RUN   TestAdd\n--- PASS: TestAdd (0.00s)\nok  \tx.com/tl/calc\t0.1s\n";
    let host = MockProcessHost::new().on("go test -run ^(TestAdd)$ -v x.com/tl/calc", MockRun::ok(again)).on("go test", failing(output));
    let test = "package calc\n\nfunc TestAdd(t *testing.T) {\n\tif Add(1, 2) != 3 {\n\t\tt.Errorf(\"expected 3\")\n\t}\n}\n";
    let fs = MemoryFs::new()
        .with_file("/w/go.mod", "module x.com/tl\n")
        .with_file("/w/calc/calc_test.go", test)
        .with_file("/w/calc_test.go", "func TestAdd(t *testing.T) {}\n");
    let mut ide = Ide::new(test_services_with(fs, host));
    ide.open_folder("/w").unwrap();
    run_all(&mut ide, &["go", "test", "-v", "./..."]);
    assert_eq!(ide.run.problems[0].path, "/w/calc/calc_test.go");
    assert_eq!(ide.failure_place(0), Some(place("/w/calc/calc_test.go", 5, 1)));
    assert_eq!(rows(&ide)[1..], ["test-group x.com/tl/calc (1 failed)", "test TestAdd (failed)", "test-group x.com/tl (1 passed)"]);
    command(&mut ide, "test.open_selected");
    assert_eq!(caret(&ide), ("/w/calc/calc_test.go".into(), 3));
    command(&mut ide, "test.run_selected");
    assert_eq!(rows(&ide)[..3], ["test-counts 2 passed", "test-group x.com/tl/calc (1 passed)", "test TestAdd (passed)"]);
}

/// What a tool answers, now or once its work is done.
#[test]
fn agents_open_and_read_a_test_by_name() {
    let mut ide = tested(MockProcessHost::new().on("cargo test", failing(OUTPUT)));
    let ran = |ide: &mut Ide, tool: &str, name: &str| call(ide, tool, json!({ "name": name }));
    assert_eq!(ran(&mut ide, "test.open", "adds").unwrap(), json!({ "path": "/w/src/a.rs", "line": 2, "column": 1 }));
    assert_eq!(ran(&mut ide, "test.open", "a::fails").unwrap()["line"], 8);
    let output = ran(&mut ide, "test.output", "fails").unwrap();
    assert_eq!(output[1], "thread 'a::fails' panicked at src/a.rs:8:5:");
    assert!(ran(&mut ide, "test.open", "gone").unwrap_err().contains("no test `gone`"));
    let results = call(&mut ide, "test.results", Value::Null).unwrap();
    assert_eq!(results[1], json!({ "name": "a::fails", "outcome": "failed", "group": "app (src/lib.rs)" }));
}

#[test]
fn agents_run_a_test_of_any_language_again_by_name() {
    let output = "tests/test_calc.py::TestX::test_add PASSED\ntests/test_calc.py::TestX::test_bad FAILED\n";
    let again = MockRun::ok("tests/test_calc.py::TestX::test_bad PASSED\n");
    let host = MockProcessHost::new().on("python -m pytest -v tests/test_calc.py::TestX::test_bad", again).on("python -m pytest", failing(output));
    let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/w/tests/test_calc.py", "class TestX:\n"), host));
    ide.open_folder("/w").unwrap();
    run_all(&mut ide, &["python", "-m", "pytest", "-v"]);
    assert_eq!(rows(&ide)[0], "test-counts 1 failed, 1 passed");
    ide.run_command("test.run", json!({ "name": "test_bad" })).unwrap();
    run_to_end(&mut ide);
    ide.paint();
    assert_eq!(rows(&ide)[0], "test-counts 2 passed");
    assert!(ide.run_command("test.run", json!({ "name": "gone" })).is_err());
}

fn told(list: &TestList) -> Vec<(String, TestOutcome)> {
    list.iter().map(|test| (test.name.clone(), test.outcome)).collect()
}

fn again(places: &[usize]) -> RunConfig {
    RunConfig { again: Some(places.to_vec()), ..RunConfig::new("again", Action::Test, Toolchain::Script) }
}

#[test]
fn a_tool_that_only_names_what_failed_says_by_its_silence_what_passed() {
    let mut list = TestList::default();
    list.begin(&RunConfig::new("mvn", Action::Test, Toolchain::Script));
    let lines = [
        "[ERROR] Tests run: 3, Failures: 1, Errors: 0, Skipped: 0, Time elapsed: 0.05 s <<< FAILURE! -- in app.CalcTest",
        "[ERROR] app.CalcTest.adds -- Time elapsed: 0.01 s <<< FAILURE!",
    ];
    lines.iter().for_each(|line| list.feed(line));
    list.finish(false);
    assert_eq!(told(&list), [("adds".into(), TestOutcome::Failed)], "the class made room for its test");
    list.begin(&again(&[0]));
    assert_eq!(told(&list), [("adds".into(), TestOutcome::Running)]);
    list.feed("[INFO] Tests run: 1, Failures: 0, Errors: 0, Skipped: 0, Time elapsed: 0.05 s -- in app.CalcTest");
    assert_eq!(told(&list), [("adds".into(), TestOutcome::Passed)]);

    let mut list = TestList::default();
    list.add(TestResult::new(TestTool::Ruby, "Calc fails", TestOutcome::Failed));
    list.begin(&again(&[0]));
    list.finish(true);
    assert_eq!(told(&list), [("Calc fails".into(), TestOutcome::Passed)]);
}

#[test]
fn lines_that_a_program_takes_back_count_for_nothing() {
    let mut list = TestList::default();
    list.hold();
    list.feed("test a ... FAILED");
    assert!(told(&list).is_empty(), "the line may still change");
    list.drop_held();
    list.hold();
    list.feed("test a ... ok");
    list.finish(true);
    assert_eq!(told(&list), [("a".into(), TestOutcome::Passed)]);
}
