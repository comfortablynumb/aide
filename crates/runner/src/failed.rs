//! The command that runs again only the tests that failed.

use crate::config::{RunConfig, Toolchain};
use crate::tests_parser::{TestOutcome, TestResult};
use aide_process::CommandSpec;
use aide_workspace::file_name_of;

/// Name of the configurations made here.
pub const FAILED_TESTS: &str = "failed tests";

/// Turns the test run `config` into one of the tests that failed in it.
/// `output` is what it printed: `go test` names the packages there.
pub fn failed_config<'a>(config: &RunConfig, results: &[TestResult], output: impl Iterator<Item = &'a str>) -> Result<RunConfig, String> {
    let failed: Vec<&str> = results.iter().filter(|test| test.outcome == TestOutcome::Failed).map(|test| test.name.as_str()).collect();

    if failed.is_empty() {
        return Err("no test failed in the last run".to_string());
    }

    let mut again = config.clone();
    let step = again.steps.last_mut().ok_or("the test run has no command")?;
    let program = file_name_of(&step.program).trim_end_matches(".exe").to_string();

    match (program.as_str(), step.args.first().map(String::as_str)) {
        ("cargo", _) => cargo(step, &failed),
        ("go", Some("test")) => go(step, &failed, output),
        // One test of GoogleTest, which may be several with values.
        (_, Some(first)) if first.starts_with("--gtest_filter=") => step.args[0] = format!("--gtest_filter={}", failed.join(":")),
        _ if config.toolchain == Toolchain::CMake && config.program.is_some() => {}
        ("ctest", _) => step.args.extend(["-R".to_string(), alternatives(&failed)]),
        _ => return Err(format!("AIDE does not know how to run single tests with `{program}`")),
    }

    again.name = FAILED_TESTS.to_string();
    Ok(again)
}

/// A regular expression for exactly these names.
pub(crate) fn alternatives(names: &[&str]) -> String {
    let escaped = |name: &&str| name.chars().flat_map(|c| (!c.is_alphanumeric() && c != '_').then_some('\\').into_iter().chain([c])).collect::<String>();
    format!("^({})$", names.iter().map(escaped).collect::<Vec<_>>().join("|"))
}

/// The test programs take any number of names behind `--`.
fn cargo(step: &mut CommandSpec, failed: &[&str]) {
    if !step.args.iter().any(|arg| arg == "--") {
        step.args.push("--".to_string());
    }

    step.args.push("--exact".to_string());
    step.args.extend(failed.iter().map(|name| name.to_string()));
}

/// Go takes the names of whole tests, so a failed part runs its test, and
/// only in the packages that failed.
fn go<'a>(step: &mut CommandSpec, failed: &[&str], output: impl Iterator<Item = &'a str>) {
    let mut names: Vec<&str> = failed.iter().filter_map(|name| name.split('/').next()).collect();
    names.sort_unstable();
    names.dedup();
    let mut packages: Vec<String> = output.filter_map(failed_package).map(str::to_string).collect();
    packages.dedup();

    if let Some(at) = step.args.iter().position(|arg| arg == "-run") {
        step.args.drain(at..(at + 2).min(step.args.len()));
    }

    if !packages.is_empty() {
        step.args.retain(|arg| arg != "./...");
    }

    let at = step.args.len().min(1);
    step.args.splice(at..at, ["-run".to_string(), alternatives(&names)]);
    step.args.extend(packages.into_iter().filter(|_| !step.args.iter().any(|arg| arg == ".")).collect::<Vec<_>>());
}

/// The package of a line such as `FAIL example.com/app/calc 0.31s`,
/// which has tabs between its parts.
fn failed_package(line: &str) -> Option<&str> {
    let package = line.strip_prefix("FAIL\t")?.split('\t').next()?;
    package.split(' ').next().filter(|package| !package.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Action;

    fn again(command: &[&str], failed: &[&str], output: &str) -> String {
        let config = RunConfig::new("all", Action::Test, Toolchain::Cargo).step(CommandSpec::new(command[0]).args(command[1..].iter().copied()));
        let mut results: Vec<TestResult> = failed.iter().map(|name| TestResult { name: name.to_string(), outcome: TestOutcome::Failed }).collect();
        results.push(TestResult { name: "fine".into(), outcome: TestOutcome::Passed });
        failed_config(&config, &results, output.lines()).map_or_else(|error| error, |config| config.steps[0].display())
    }

    #[test]
    fn each_tool_gets_the_names_its_way() {
        assert_eq!(again(&["cargo", "test"], &["a::b", "c"], ""), "cargo test -- --exact a::b c");
        assert_eq!(again(&["cargo", "test", "x", "--", "--nocapture"], &["m::x"], ""), "cargo test x -- --nocapture --exact m::x");
        assert_eq!(again(&["ctest", "-C", "Debug"], &["adds.ok", "b"], ""), "ctest -C Debug -R ^(adds\\.ok|b)$");
        assert_eq!(again(&["make", "check"], &["a"], ""), "AIDE does not know how to run single tests with `make`");
        assert_eq!(again(&["cargo", "test"], &[], ""), "no test failed in the last run");
    }

    #[test]
    fn go_runs_whole_tests_in_the_packages_that_failed() {
        let output =
            "--- FAIL: TestAdd (0.00s)\nFAIL\nFAIL\texample.com/app/calc\t0.31s\nok  \texample.com/app\t0.1s\nFAIL\texample.com/app/io [build failed]\n";
        let failed = ["TestAdd/negative", "TestAdd", "TestSum"];
        let expected = "go test -run ^(TestAdd|TestSum)$ -v example.com/app/calc example.com/app/io";
        assert_eq!(again(&["go", "test", "-v", "./..."], &failed, output), expected);
        assert_eq!(again(&["go", "test", "-v", "-run", "^TestAdd$", "."], &["TestAdd"], "FAIL\tx/y\t1s"), "go test -run ^(TestAdd)$ -v .");
    }
}
