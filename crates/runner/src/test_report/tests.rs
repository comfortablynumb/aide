use super::*;

/// What the lines of a test run say: `group|name|outcome`, and where a
/// failed test is.
fn read(output: &str) -> Vec<String> {
    let mut reader = TestReader::new(true);
    output.lines().filter_map(|line| reader.feed(line)).map(shown).collect()
}

fn shown(event: TestEvent) -> String {
    match event {
        TestEvent::Ended(test) => {
            let place = test.place.map(|place| format!(" at {}:{}", place.0, place.1)).unwrap_or_default();
            format!("{}|{}|{:?}{place}", test.group, test.name, test.outcome)
        }
        TestEvent::Belong(group) => format!("those are of {group}"),
        TestEvent::Placed(title, place) => format!("{title} at {}:{}", place.0, place.1),
    }
}

fn outcome(line: &str) -> Option<(String, TestOutcome)> {
    match TestReader::new(false).feed(line) {
        Some(TestEvent::Ended(result)) => Some((result.name, result.outcome)),
        _ => None,
    }
}

#[test]
fn recognises_each_runner() {
    assert_eq!(outcome("test buffer::tests::undo ... ok"), Some(("buffer::tests::undo".into(), TestOutcome::Passed)));
    assert_eq!(outcome("test a::b ... FAILED"), Some(("a::b".into(), TestOutcome::Failed)));
    assert_eq!(outcome("test slow ... ignored, needs network"), Some(("slow".into(), TestOutcome::Skipped)));
    assert_eq!(outcome("test a::stops - should panic ... ok"), Some(("a::stops".into(), TestOutcome::Passed)));
    assert_eq!(outcome("    --- FAIL: TestAdd/negative (0.00s)"), Some(("TestAdd/negative".into(), TestOutcome::Failed)));
    assert_eq!(outcome("--- PASS: TestAdd (0.00s)"), Some(("TestAdd".into(), TestOutcome::Passed)));
    assert_eq!(outcome("1/2 Test #1: math_ok .........   Passed    0.01 sec"), Some(("math_ok".into(), TestOutcome::Passed)));
    assert_eq!(outcome("2/2 Test #2: math_bad ........***Failed    0.01 sec"), Some(("math_bad".into(), TestOutcome::Failed)));
    assert_eq!(outcome(" 2/12 Test  #2: adds two numbers ...***Not Run   0.00 sec"), Some(("adds two numbers".into(), TestOutcome::Skipped)));
    assert_eq!(outcome("[       OK ] Sum.adds (0 ms)"), Some(("Sum.adds".into(), TestOutcome::Passed)));
    assert_eq!(outcome("[  FAILED  ] All/Sum.adds/2, where GetParam() = 3 (1 ms)"), Some(("All/Sum.adds/2".into(), TestOutcome::Failed)));
    assert_eq!(outcome("[  FAILED  ] Sum.adds"), None, "the list at the end");
    assert_eq!(outcome("[----------] 2 tests from Sum (0 ms total)"), None);
    assert_eq!(outcome("test result: ok. 3 passed; 0 failed"), None);
    assert_eq!(outcome("running 3 tests"), None);
    assert_eq!(outcome("        FAIL [   0.021s] ( 3/12) app::bin/app calc::adds"), Some(("calc::adds".into(), TestOutcome::Failed)));
    assert_eq!(outcome("\u{2713} saved"), None, "any program may print that");
}

#[test]
fn cargo_says_which_program_the_tests_are_in() {
    let output = "     Running unittests src\\lib.rs (target\\debug\\deps\\my_app-0f1e2d3c4b5a6978.exe)\nrunning 2 tests\ntest a::b ... ok\n\
                  \x20    Running tests/all.rs (target/debug/deps/all-0f1e2d3c4b5a6978)\ntest a::c ... FAILED\nrunning 1 test\ntest d ... ok\n\
                  \x20  Doc-tests my_app\nrunning 1 test\ntest src/lib.rs - add (line 3) ... ok";
    let found = read(output);
    let expected = [
        "my_app (src/lib.rs)|a::b|Passed",
        "my_app (src/lib.rs)|a::c|Failed",
        "all (tests/all.rs)|d|Passed",
        "my_app (documentation)|src/lib.rs - add (line 3)|Passed",
    ];
    assert_eq!(found, expected, "what Cargo says of the next program may come before the last results");
}

#[test]
fn go_names_the_package_behind_its_tests() {
    let output = "=== RUN   TestAdd\n    calc_test.go:5: expected 3\n--- FAIL: TestAdd (0.01s)\n    --- PASS: TestAdd/positive (0.00s)\nFAIL\n\
                  FAIL\tx.com/tl/calc\t0.250s\nok  \tx.com/tl\t(cached)\n?   \tx.com/tl/none\t[no test files]\nFAIL\tx.com/tl/bad [build failed]";
    let expected = ["|TestAdd|Failed", "|TestAdd/positive|Passed", "those are of x.com/tl/calc", "those are of x.com/tl", "|x.com/tl/bad|Failed"];
    assert_eq!(read(output), expected);
}

#[test]
fn python_has_two_ways_to_tell() {
    let pytest = "tests/test_a.py::test_x[1-2] PASSED      [ 50%]\ntests/test_a.py::TestY::test_z FAILED     [100%]\n\
                  FAILED tests/test_a.py::TestY::test_z - assert 1 == 2\n[gw1] [ 50%] PASSED tests/test_b.py::test_q";
    let expected =
        ["tests/test_a.py|test_x[1-2]|Passed", "tests/test_a.py|TestY::test_z|Failed", "tests/test_a.py|TestY::test_z|Failed", "tests/test_b.py|test_q|Passed"];
    assert_eq!(read(pytest), expected);
    let unittest = "test_add (tests.test_calc.CalcTest.test_add) ... ok\ntest_bad (tests.test_calc.CalcTest.test_bad)\nSays that ... much ... FAIL\n\
                    test_later (tests.test_calc.CalcTest) ... skipped 'later'\ntest_parts (tests.test_calc.CalcTest.test_parts) ... \n\
                    \x20 test_parts (tests.test_calc.CalcTest.test_parts) (i=1) ... FAIL\nERROR: test_crash (tests.test_calc.CalcTest.test_crash)";
    let expected = [
        "tests.test_calc|CalcTest.test_add|Passed",
        "tests.test_calc|CalcTest.test_bad|Failed",
        "tests.test_calc|CalcTest.test_later|Skipped",
        "tests.test_calc|CalcTest.test_parts|Failed",
        "tests.test_calc|CalcTest.test_crash|Failed",
    ];
    assert_eq!(read(unittest), expected);
}

#[test]
fn node_marks_titles_in_suites() {
    let spec = "\u{25b6} math\n  \u{2714} adds (1.4548ms)\n  \u{2716} fails badly (2.5615ms)\n  \u{25b6} deep\n    \u{2714} works (0.1116ms)\n  \u{2714} deep (0.228ms)\n\
                \u{2716} math (4.9722ms)\n\u{2714} top level (0.0633ms)\n\u{fe63} later (0.5888ms) # SKIP\n\u{2139} tests 8\n\n\u{2716} failing tests:\n\n\
                test at a.test.js:5:3\n\u{2716} fails badly (2.5615ms)\n  AssertionError [ERR_ASSERTION]: 2 == 3";
    let expected = [
        "|math > adds|Passed",
        "|math > fails badly|Failed",
        "|math > deep > works|Passed",
        "|top level|Passed",
        "|later|Skipped",
        "fails badly at a.test.js:5",
    ];
    assert_eq!(read(spec), expected);
    let tap = "TAP version 13\n# Subtest: math\n    # Subtest: adds\n    ok 1 - adds\n      ---\n      duration_ms: 0.6757\n      ...\n    # Subtest: fails\n    \
               not ok 2 - fails\n      ---\n      location: 'C:\\\\w\\\\a.test.js:5:3'\n      ...\n    1..2\nnot ok 1 - math\n  ---\n  location: 'C:\\\\w\\\\a.test.js:3:1'\n  ...\n\
               # Subtest: later\nok 2 - later # SKIP\nok 3 - math";
    let expected = ["|math > adds|Passed", "|math > fails|Failed", "fails at C:\\w\\a.test.js:5", "|later|Skipped", "|math|Passed"];
    assert_eq!(read(tap), expected);
}

#[test]
fn the_runners_of_javascript_tell_files_and_titles() {
    let jest = "PASS src/a.test.js (5.2 s)\nFAIL src/b.test.js\n  math\n    \u{2713} adds (2 ms)\n    \u{2715} fails (3 ms)\n    \u{25cb} skipped later\n  \
                \u{25cf} math \u{203a} fails\n\n    expect(received).toBe(expected)\n  \u{25cf} Console";
    let expected = [
        "|src/a.test.js|Passed",
        "|src/b.test.js|Failed",
        "src/b.test.js|math > adds|Passed",
        "src/b.test.js|math > fails|Failed",
        "src/b.test.js|math > skipped later|Skipped",
        "src/b.test.js|math > fails|Failed",
    ];
    assert_eq!(read(jest), expected);
    let vitest = " \u{2713} src/a.test.ts (3 tests) 2ms\n \u{276f} src/b.test.ts (2 tests | 1 failed) 5ms\n   \u{2713} math > adds 1ms\n   \u{d7} math > fails 3ms\n     \
                  \u{2192} expected 2 to be 3\n\n FAIL  src/b.test.ts > math > fails\n \u{276f} src/b.test.ts:5:10\n \u{2713} src/c.test.ts > math > adds 1ms";
    let expected = [
        "|src/a.test.ts|Passed",
        "|src/b.test.ts|Failed",
        "src/b.test.ts|math > adds|Passed",
        "src/b.test.ts|math > fails|Failed",
        "src/b.test.ts|math > fails|Failed",
        "src/c.test.ts|math > adds|Passed",
    ];
    assert_eq!(read(vitest), expected);
    let mocha = "\n  math\n    \u{2714} adds\n    1) fails\n\n  1 passing (5ms)\n  1 failing\n\n  1) math\n       fails:\n     AssertionError";
    assert_eq!(read(mocha), ["|math > adds|Passed", "|math > fails|Failed"]);
    let bun = "src/a.test.ts:\n(pass) math > adds [0.12ms]\n(fail) math > fails [1.00ms]";
    assert_eq!(read(bun), ["src/a.test.ts|math > adds|Passed", "src/a.test.ts|math > fails|Failed"]);
    assert_eq!(read("running 2 tests from ./a_test.ts\nadds ... ok (1ms)\nfails ... FAILED (2ms)"), ["a_test.ts|adds|Passed", "a_test.ts|fails|Failed"]);
}

#[test]
fn other_tools_have_lines_of_their_own() {
    let net =
        "Test run for D:\\w\\bin\\Calc.Tests.dll (.NETCoreApp,Version=v9.0)\n  Passed Calc.Tests.Adds(x: 1.5) [12 ms]\n  Failed Calc.Tests.Fails [< 1 ms]";
    assert_eq!(read(net), ["Calc.Tests.dll|Calc.Tests.Adds(x: 1.5)|Passed", "Calc.Tests.dll|Calc.Tests.Fails|Failed"]);
    assert_eq!(read("CalcTest > adds() PASSED\nCalcTest > fails() FAILED"), ["CalcTest|adds()|Passed", "CalcTest|fails()|Failed"]);
    let maven = "[ERROR] Tests run: 3, Failures: 1, Errors: 0, Skipped: 0, Time elapsed: 0.05 s <<< FAILURE! -- in com.app.CalcTest\n\
                 [ERROR] com.app.CalcTest.adds -- Time elapsed: 0.01 s <<< FAILURE!\n[INFO] Tests run: 2, Failures: 0, Errors: 0, Skipped: 0, Time elapsed: 0.05 s - in com.app.IoTest";
    assert_eq!(read(maven), ["|com.app.CalcTest|Failed", "com.app.CalcTest|adds|Failed", "|com.app.IoTest|Passed"]);
    let ruby = "CalcTest#test_adds = 0.00 s = .\nCalcTest#test_bad = 0.01 s = F\n  1) Failure:\nCalcTest#test_bad [test/calc_test.rb:5]:\n  1) Calc fails\nrspec ./spec/calc_spec.rb:9 # Calc fails";
    let expected = [
        "|CalcTest#test_adds|Passed",
        "|CalcTest#test_bad|Failed",
        "|CalcTest#test_bad|Failed at test/calc_test.rb:5",
        "|Calc fails|Failed",
        "|Calc fails|Failed at spec/calc_spec.rb:9",
    ];
    assert_eq!(read(ruby), expected);
    assert_eq!(read("  1) test fails (CalcTest)"), ["CalcTest|test fails|Failed"]);
    assert_eq!(
        read("Calc (Tests\\Calc)\n \u{2714} Adds two numbers\n \u{2718} Fails\n   \u{2502} no"),
        ["|Calc > Adds two numbers|Passed", "|Calc > Fails|Failed"]
    );
    assert_eq!(read("1) Tests\\CalcTest::testFails"), ["|Tests\\CalcTest::testFails|Failed"]);
    let swift = "Test Case '-[CalcTests.CalcTests testAdd]' passed (0.001 seconds).\n\u{2714} Test adds() passed after 0.001 seconds.\n\
                 \u{2718} Test fails() recorded an issue at CalcTests.swift:10:5: no\n\u{2718} Test fails() failed after 0.001 seconds with 1 issue.\n\u{2718} Test run with 2 tests failed after 0.002 seconds.";
    assert_eq!(read(swift), ["|CalcTests.CalcTests.testAdd|Passed", "|adds()|Passed", "|fails()|Failed"]);
    assert_eq!(
        read("1/2 calc.test.adds two...OK\n2/2 calc.test.fails...FAIL (TestUnexpectedResult)"),
        ["|calc.test.adds two|Passed", "|calc.test.fails|Failed"]
    );
}

#[test]
fn times_are_told_in_many_ways() {
    let times = ["0.01s", "12 ms", "0.02 sec", "< 1 ms", "1 m 2 s", "1.5ms", "(5)", "", "3"].map(forms::millis_of);
    assert_eq!(times, [Some(10.0), Some(12.0), Some(20.0), Some(1.0), Some(62_000.0), Some(1.5), None, None, None]);
}

#[test]
fn a_name_has_a_title_and_what_it_is_in() {
    let title = |tool, name: &str| {
        let test = TestResult::new(tool, name, TestOutcome::Passed);
        let (own, rest) = test.title();
        (own.to_string(), rest.to_string(), test.function().to_string())
    };
    let parts = |own: &str, rest: &str, function: &str| (own.to_string(), rest.to_string(), function.to_string());
    assert_eq!(title(TestTool::Cargo, "a::tests::adds"), parts("adds", "a::tests", "adds"));
    assert_eq!(title(TestTool::Go, "TestAdd/negative"), parts("TestAdd/negative", "", "TestAdd"));
    assert_eq!(title(TestTool::Pytest, "TestX::test_y[a::b]"), parts("test_y[a::b]", "TestX", "test_y"));
    assert_eq!(title(TestTool::Dotnet, "Calc.Tests.Adds(x: 1.5)"), parts("Adds(x: 1.5)", "Calc.Tests", "Adds"));
    assert_eq!(title(TestTool::Titles, "math > deep > works"), parts("works", "math > deep", "works"));
    assert_eq!(title(TestTool::Jvm, "adds()"), parts("adds()", "", "adds"));
}
