//! The command that runs only some tests of a run again: each tool takes
//! their names in its own way.

use crate::config::{RunConfig, Toolchain};
use crate::test_report::{TestResult, TestTool};
use aide_process::CommandSpec;
use aide_workspace::file_name_of;

/// Longest command line that Windows takes, and that its scripts do.
const LONGEST: usize = 32_000;
const LONGEST_OF_SCRIPT: usize = 8_000;

/// Turns the test run `config` into one of `tests` alone. `output` is what
/// it printed: a script says there which program it starts.
pub fn some_tests<'a>(config: &RunConfig, tests: &[&TestResult], output: impl Iterator<Item = &'a str>) -> Result<RunConfig, String> {
    let mut again = config.clone();
    let step = again.steps.last_mut().ok_or("the test run has no command")?;
    let program = program_of(step);
    let whole = config.toolchain == Toolchain::CMake && config.program.is_some();
    let done = native(step, &program, tests)
        .or_else(|| python(step, &program, tests))
        .or_else(|| script(step, &program, (tests, output)))
        .or_else(|| managed(step, &program, tests))
        .or_else(|| interpreted(step, &program, tests));

    if done.is_none() && !whole {
        return Err(format!("AIDE does not know how to run single tests with `{program}`"));
    }

    let longest = if step.program.ends_with(".cmd") || step.program.ends_with(".bat") { LONGEST_OF_SCRIPT } else { LONGEST };

    if step.display().len() > longest {
        return Err(format!("{} tests are too many to name each in one command; run all of them", tests.len()));
    }

    Ok(again)
}

/// The name of the program of a step, without the ending Windows needs.
fn program_of(step: &CommandSpec) -> String {
    let name = file_name_of(&step.program);
    [".exe", ".cmd", ".bat"].iter().find_map(|ending| name.strip_suffix(ending)).unwrap_or(name).to_string()
}

fn names<'a>(tests: &[&'a TestResult]) -> Vec<&'a str> {
    tests.iter().map(|test| test.name.as_str()).collect()
}

fn unique<T: Ord>(mut items: Vec<T>) -> Vec<T> {
    items.sort();
    items.dedup();
    items
}

/// A name with the characters taken back that mean something in a
/// regular expression.
fn escaped(name: &str) -> String {
    name.chars().flat_map(|c| (!c.is_alphanumeric() && !matches!(c, '_' | ' ')).then_some('\\').into_iter().chain([c])).collect()
}

/// A regular expression for exactly these names.
pub(crate) fn alternatives(names: &[&str]) -> String {
    format!("^({})$", names.iter().map(|name| escaped(name)).collect::<Vec<_>>().join("|"))
}

/// Cargo, Go and the programs of C and C++.
fn native(step: &mut CommandSpec, program: &str, tests: &[&TestResult]) -> Option<()> {
    match (program, step.args.first().map(String::as_str)) {
        ("cargo", Some("nextest")) => {
            let names: Vec<String> = names(tests).iter().map(|name| format!("test(={name})")).collect();
            step.args.extend(["-E".to_string(), names.join(" or ")]);
        }
        ("cargo", _) => cargo(step, &names(tests)),
        ("go", Some("test")) => go(step, tests),
        // One test of GoogleTest, which may be several with values.
        (_, Some(first)) if first.starts_with("--gtest_filter=") => step.args[0] = format!("--gtest_filter={}", names(tests).join(":")),
        ("ctest", _) => step.args.extend(["-R".to_string(), alternatives(&names(tests))]),
        _ => return None,
    }

    Some(())
}

/// The test programs take any number of names behind `--`.
fn cargo(step: &mut CommandSpec, names: &[&str]) {
    if !step.args.iter().any(|arg| arg == "--") {
        step.args.push("--".to_string());
    }

    step.args.push("--exact".to_string());
    step.args.extend(names.iter().map(|name| name.to_string()));
}

/// Go takes the names of whole tests: of several, a part runs its test.
/// Only the packages they are in are run.
fn go(step: &mut CommandSpec, tests: &[&TestResult]) {
    let wanted = match tests {
        // Each part of the name has its own expression.
        [one] => one.name.split('/').map(|part| alternatives(&[part])).collect::<Vec<_>>().join("/"),
        _ => alternatives(&unique(tests.iter().map(|test| test.function()).collect())),
    };
    let packages =
        unique(tests.iter().map(|test| if test.tool == TestTool::File { &test.name } else { &*test.group }).filter(|group| !group.is_empty()).collect());

    if let Some(at) = step.args.iter().position(|arg| arg == "-run") {
        step.args.drain(at..(at + 2).min(step.args.len()));
    }

    if !packages.is_empty() {
        step.args.retain(|arg| arg != "./...");
    }

    // A package that could not be built has no tests to choose from.
    if tests.iter().all(|test| test.tool != TestTool::File) {
        let at = step.args.len().min(1);
        step.args.splice(at..at, ["-run".to_string(), wanted]);
    }

    if !step.args.iter().any(|arg| arg == ".") {
        step.args.extend(packages.into_iter().map(str::to_string));
    }
}

/// Options of pytest and unittest that are followed by a value, and those
/// of them that choose tests.
const WITH_VALUE: [&str; 9] = ["-c", "-n", "-o", "-p", "-W", "-s", "-t", "-k", "-m"];
const CHOOSING: [&str; 5] = ["-k", "-m", "-s", "-t", "-p"];

/// The options among `args`, without what says which tests to run.
fn options(args: &[String], is_pytest: bool) -> Vec<String> {
    let chooses = |arg: &str| CHOOSING.contains(&arg) && !(is_pytest && matches!(arg, "-s" | "-p" | "-t"));
    let takes_value = |arg: &str| WITH_VALUE.contains(&arg) && !(is_pytest && matches!(arg, "-s" | "-t"));
    let mut kept = Vec::new();
    let mut args = args.iter();

    while let Some(arg) = args.next() {
        let value = if takes_value(arg) { args.next() } else { None };

        if arg.starts_with('-') && !chooses(arg) {
            kept.push(arg.clone());
            kept.extend(value.cloned());
        }
    }

    kept
}

/// pytest, unittest and Django's `manage.py test`.
fn python(step: &mut CommandSpec, program: &str, tests: &[&TestResult]) -> Option<()> {
    let runner = step.args.iter().position(|arg| matches!(arg.as_str(), "pytest" | "unittest")).map(|at| at + 1);
    let django = || step.args.iter().position(|arg| file_name_of(arg) == "manage.py").map(|at| at + 2);
    let start = if program == "pytest" { 0 } else { runner.or_else(django).filter(|_| program.starts_with("py"))? };
    let is_pytest = start == 0 || step.args.get(start - 1).is_some_and(|arg| arg == "pytest");
    let rest = step.args.split_off(start.min(step.args.len()));
    step.args.extend(options(&rest, is_pytest));
    step.args.extend(unique(tests.iter().map(|test| test.id()).collect()));
    Some(())
}

/// The option by which a test runner of JavaScript takes a pattern for the
/// titles, told by the command that the script printed.
fn title_option(command: &str) -> Option<&'static str> {
    let words: Vec<&str> = command.split_whitespace().map(file_name_of).collect();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(word));
    let all = [(&["jest", "vitest", "react-scripts"][..], "-t"), (&["mocha"], "-g"), (&["--test"], "--test-name-pattern")];
    all.iter().find(|(names, _)| has(names)).map(|(_, option)| *option)
}

/// An expression for titles that end with one of these. The full title
/// has those of the suites in front.
fn titles(tests: &[&TestResult]) -> String {
    let all = unique(tests.iter().map(|test| escaped(test.function())).collect());

    match &all[..] {
        [one] => format!("{one}$"),
        _ => format!("({})$", all.join("|")),
    }
}

/// Scripts of `package.json`, and the runners that need none.
fn script<'a>(step: &mut CommandSpec, program: &str, (tests, mut output): (&[&TestResult], impl Iterator<Item = &'a str>)) -> Option<()> {
    let has = |word: &str| step.args.iter().any(|arg| arg == word);

    match program {
        "node" if has("--test") => step.args.insert(0, format!("--test-name-pattern={}", titles(tests))),
        "deno" => step.args.extend(["--filter".to_string(), format!("/{}/", titles(tests))]),
        "bun" if step.args.first().is_some_and(|arg| arg == "test") => step.args.extend(["-t".to_string(), titles(tests)]),
        "npm" | "pnpm" | "yarn" | "bun" => {
            let option = output.find_map(|line| title_option(line.strip_prefix("> ").or_else(|| line.strip_prefix("$ "))?))?;

            if program == "npm" && !has("--") {
                step.args.push("--".to_string());
            }

            step.args.push(format!("{option}={}", titles(tests)));
        }
        "npx" | "bunx" => step.args.push(format!("{}={}", title_option(&step.display())?, titles(tests))),
        "jest" | "vitest" => step.args.extend(["-t".to_string(), titles(tests)]),
        "mocha" => step.args.extend(["-g".to_string(), titles(tests)]),
        _ => return None,
    }

    Some(())
}

/// Maven takes the methods of a class together: `CalcTest#adds+fails`.
fn maven(tests: &[&TestResult]) -> String {
    let mut classes: Vec<(&str, Vec<&str>)> = Vec::new();

    for test in tests {
        let (class, method) = if test.tool == TestTool::File { (test.name.as_str(), None) } else { (&*test.group, Some(test.function())) };

        match classes.iter_mut().find(|(known, _)| *known == class) {
            Some((_, methods)) => methods.extend(method),
            None => classes.push((class, method.into_iter().collect())),
        }
    }

    let one = |(class, methods): &(&str, Vec<&str>)| if methods.is_empty() { class.to_string() } else { format!("{class}#{}", methods.join("+")) };
    classes.iter().map(one).collect::<Vec<_>>().join(",")
}

/// The tools of .NET, the Java world and Swift.
fn managed(step: &mut CommandSpec, program: &str, tests: &[&TestResult]) -> Option<()> {
    let functions = || unique(tests.iter().map(|test| test.function()).collect()).join("|");

    match program {
        "dotnet" => {
            // Some frameworks only tell the name of the method.
            let full = |test: &&TestResult| test.name.split('(').next().map(|name| if name.contains('.') { name.to_string() } else { format!(".{name}") });
            let names = unique(tests.iter().filter_map(full).map(|name| format!("FullyQualifiedName~{name}")).collect());
            step.args.extend(["--filter".to_string(), names.join("|")]);
        }
        "mvn" | "mvnw" => step.args.extend([format!("-Dtest={}", maven(tests)), "-Dsurefire.failIfNoSpecifiedTests=false".to_string()]),
        "gradle" | "gradlew" => {
            let name = |test: &&TestResult| format!("*{}.{}", test.group, test.function());
            step.args.extend(unique(tests.iter().map(name).collect()).into_iter().flat_map(|name| ["--tests".to_string(), name]));
        }
        "swift" => step.args.extend(["--filter".to_string(), format!("[./]({})(\\(\\))?$", functions())]),
        _ => return None,
    }

    Some(())
}

/// PHPUnit and the runners of Ruby.
fn interpreted(step: &mut CommandSpec, program: &str, tests: &[&TestResult]) -> Option<()> {
    let has = |word: &str| step.args.iter().any(|arg| file_name_of(arg) == word);

    match program {
        "php" | "phpunit" if program == "phpunit" || has("phpunit") => {
            // The titles of TestDox are the names with spaces in them.
            let name = |test: &&TestResult| test.function().split_whitespace().collect::<Vec<_>>().join("_?");
            let names = unique(tests.iter().map(name).collect()).join("|");
            step.args.extend(["--filter".to_string(), format!("/::(test_?)?({names})\\b/i")]);
        }
        "rspec" | "bundle" if program == "rspec" || has("rspec") => {
            let places: Option<Vec<String>> = tests.iter().map(|test| test.place.as_ref().map(|place| format!("{}:{}", place.0, place.1))).collect();
            step.args.extend(places?);
        }
        "rake" | "bundle" if program == "rake" || has("rake") => {
            step.args.push(format!("TESTOPTS=--name=/{}/", alternatives(&unique(tests.iter().map(|test| test.function()).collect()))));
        }
        _ => return None,
    }

    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Action;
    use crate::test_report::{TestEvent, TestOutcome, TestReader};

    /// The command that runs the failed tests of `output` again.
    fn again(command: &str, output: &str) -> String {
        let mut reader = TestReader::new(true);
        let mut results: Vec<TestResult> = Vec::new();

        for event in output.lines().filter_map(|line| reader.feed(line)) {
            match event {
                TestEvent::Ended(result) => results.push(result),
                TestEvent::Belong(group) => results.iter_mut().filter(|test| test.group.is_empty()).for_each(|test| test.group = group.clone()),
                TestEvent::Placed(..) => {}
            }
        }

        let (program, args) = command.split_once(' ').unwrap();
        let config = RunConfig::new("all", Action::Test, Toolchain::Script).step(CommandSpec::new(program).args(args.split(' ')));
        let failed: Vec<&TestResult> = results.iter().filter(|test| test.outcome == TestOutcome::Failed).collect();
        some_tests(&config, &failed, output.lines()).map_or_else(|error| error, |config| config.steps[0].display())
    }

    #[test]
    fn each_tool_gets_the_names_its_way() {
        assert_eq!(again("cargo test", "test a::b ... FAILED\ntest fine ... ok\ntest c ... FAILED"), "cargo test -- --exact a::b c");
        assert_eq!(again("cargo test x -- --nocapture", "test m::x ... FAILED"), "cargo test x -- --nocapture --exact m::x");
        let ctest = "1/3 Test #1: adds.ok ....   Passed  0.01 sec\n2/3 Test #2: adds.no ....***Failed  0.01 sec\n3/3 Test #3: b .........***Failed  0.01 sec";
        assert_eq!(again("ctest -C Debug", ctest), "ctest -C Debug -R ^(adds\\.no|b)$");
        assert_eq!(again("make check", "test a ... FAILED"), "AIDE does not know how to run single tests with `make`");
        let many: String = (0..2000).map(|number| format!("test module::of::tests::number_{number} ... FAILED\n")).collect();
        assert_eq!(again("cargo test", &many), "2000 tests are too many to name each in one command; run all of them");
        assert_eq!(again("cargo nextest run", "        FAIL [   0.021s] app calc::adds"), "cargo nextest run -E test(=calc::adds)");
    }

    #[test]
    fn go_runs_whole_tests_in_the_packages_that_failed() {
        let output = "    --- FAIL: TestAdd/negative (0.00s)\n--- FAIL: TestAdd (0.00s)\n--- PASS: TestFine (0.00s)\nFAIL\nFAIL\texample.com/app/calc\t0.31s\n\
                      ok  \texample.com/app\t0.1s\n--- FAIL: TestSum (0.00s)\nFAIL\texample.com/app/io\t0.1s\n";
        let expected = "go test -run ^(TestAdd|TestSum)$ -v example.com/app/calc example.com/app/io";
        assert_eq!(again("go test -v ./...", output), expected);
        assert_eq!(again("go test -v -run ^TestAdd$ .", "--- FAIL: TestAdd (0.00s)\nFAIL\tx/y\t1s"), "go test -run ^(TestAdd)$ -v .");
        assert_eq!(
            again("go test -v ./...", "--- FAIL: TestAdd/too_big (0.00s)\nFAIL\tx/y\t1s"),
            "go test -run ^(TestAdd)$/^(too_big)$ -v x/y",
            "one part alone"
        );
        assert_eq!(again("go test -v ./...", "FAIL\tx/bad [build failed]"), "go test -v x/bad");
    }

    #[test]
    fn python_takes_the_places_of_the_tests() {
        let pytest = "tests/test_a.py::TestX::test_y[1] FAILED\ntests/test_b.py::test_z ERROR";
        assert_eq!(again("python -m pytest -v tests", pytest), "python -m pytest -v tests/test_a.py::TestX::test_y[1] tests/test_b.py::test_z");
        assert_eq!(again("pytest -q -n 4 -k adds tests", "tests/test_b.py::test_z FAILED"), "pytest -q -n 4 tests/test_b.py::test_z");
        let unittest = "test_bad (tests.test_calc.CalcTest.test_bad) ... FAIL";
        assert_eq!(again("python -m unittest discover -s tests -v", unittest), "python -m unittest -v tests.test_calc.CalcTest.test_bad");
        assert_eq!(again("python manage.py test", unittest), "python manage.py test tests.test_calc.CalcTest.test_bad");
    }

    #[test]
    fn scripts_take_a_pattern_for_the_titles() {
        let failed = "\u{2716} adds (x) (1ms)";
        assert_eq!(again("npm run test", &format!("> shop@1.0.0 test\n> node --test\n\n{failed}")), "npm run test -- \"--test-name-pattern=adds \\(x\\)$\"");
        assert_eq!(again("pnpm run test", &format!("> vitest run\n{failed}\n\u{2716} b")), "pnpm run test \"-t=(adds \\(x\\)|b)$\"");
        assert_eq!(again("npm run test", failed), "AIDE does not know how to run single tests with `npm`");
        assert_eq!(again("npx jest --ci", failed), "npx jest --ci \"-t=adds \\(x\\)$\"");
        assert_eq!(again("node --test", failed), "node \"--test-name-pattern=adds \\(x\\)$\" --test");
        assert_eq!(again("bun test", "(fail) math > adds [1ms]"), "bun test -t adds$");
        assert_eq!(again("deno test", "adds ... FAILED (2ms)"), "deno test --filter /adds$/");
    }

    #[test]
    fn the_tools_of_other_languages_have_filters() {
        assert_eq!(
            again("dotnet test a.csproj", "  Failed Calc.Tests.Adds(x: 1) [1 ms]\n  Failed Fails [1 ms]"),
            "dotnet test a.csproj --filter FullyQualifiedName~.Fails|FullyQualifiedName~Calc.Tests.Adds"
        );
        let maven = "[ERROR] com.app.CalcTest.adds -- Time elapsed: 0.01 s <<< FAILURE!\n[ERROR] com.app.CalcTest.subtracts -- Time elapsed: 0.01 s <<< ERROR!";
        assert_eq!(again("mvnw.cmd test", maven), "mvnw.cmd test -Dtest=com.app.CalcTest#adds+subtracts -Dsurefire.failIfNoSpecifiedTests=false");
        assert_eq!(again("gradlew.bat test", "CalcTest > adds() FAILED"), "gradlew.bat test --tests *CalcTest.adds");
        assert_eq!(
            again("php vendor/bin/phpunit --testdox", "Calc (Tests\\Calc)\n \u{2718} Adds two"),
            "php vendor/bin/phpunit --testdox --filter /::(test_?)?(Adds_?two)\\b/i"
        );
        assert_eq!(again("bundle exec rspec", "rspec ./spec/calc_spec.rb:9 # Calc fails"), "bundle exec rspec spec/calc_spec.rb:9");
        assert_eq!(again("rake test", "CalcTest#test_bad = 0.01 s = F"), "rake test TESTOPTS=--name=/^(test_bad)$/");
    }
}
