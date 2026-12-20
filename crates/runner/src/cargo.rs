use crate::config::{Action, RunConfig, Toolchain};
use aide_process::{CommandSpec, ProcessHost};
use serde_json::Value;

/// Configurations of the Cargo workspace rooted at `dir`.
pub fn configs(dir: &str, host: &dyn ProcessHost) -> Result<Vec<RunConfig>, String> {
    let spec = CommandSpec::new("cargo").args(["metadata", "--no-deps", "--format-version", "1"]).cwd(dir);
    let captured = host.capture(&spec).map_err(|error| error.to_string())?;

    if !captured.success() {
        return Err(format!("cargo metadata failed: {}", captured.stderr.lines().next().unwrap_or("unknown error")));
    }

    let metadata: Value = serde_json::from_str(&captured.stdout).map_err(|error| format!("cargo metadata: {error}"))?;
    Ok(from_metadata(dir, &metadata))
}

fn cargo(dir: &str, args: &[&str]) -> CommandSpec {
    CommandSpec::new("cargo").args(args.iter().copied()).cwd(dir)
}

fn from_metadata(dir: &str, metadata: &Value) -> Vec<RunConfig> {
    let target_dir = metadata["target_directory"].as_str().unwrap_or("target").replace('\\', "/");
    let mut configs = Vec::new();

    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();

        for target in package["targets"].as_array().into_iter().flatten() {
            configs.extend(runnable(dir, name, target, &target_dir));
        }
    }

    configs.push(RunConfig::new("cargo build", Action::Build, Toolchain::Cargo).step(cargo(dir, &["build"])));
    configs.push(RunConfig::new("cargo check", Action::Build, Toolchain::Cargo).step(cargo(dir, &["check", "--all-targets"])));
    configs.push(RunConfig::new("cargo test", Action::Test, Toolchain::Cargo).step(cargo(dir, &["test"])));
    configs
}

/// A run configuration for a `bin` or `example` target.
fn runnable(dir: &str, package: &str, target: &Value, target_dir: &str) -> Option<RunConfig> {
    let kinds: Vec<&str> = target["kind"].as_array()?.iter().filter_map(Value::as_str).collect();
    let name = target["name"].as_str()?;
    let (flag, folder) = match *kinds.first()? {
        "bin" => ("--bin", "debug"),
        "example" => ("--example", "debug/examples"),
        _ => return None,
    };
    let label = if flag == "--bin" { name.to_string() } else { format!("{name} (example)") };
    let mut config = RunConfig::new(label, Action::Run, Toolchain::Cargo);
    config.steps.push(cargo(dir, &["build", "--package", package, flag, name]));
    let program = format!("{target_dir}/{folder}/{name}{}", std::env::consts::EXE_SUFFIX);
    config.steps.push(CommandSpec::new(program.clone()).cwd(dir));
    config.program = Some(program);
    config.source = target["src_path"].as_str().map(|path| path.replace('\\', "/"));
    Some(config)
}

/// A configuration running one test function by name filter.
pub fn test_config(dir: &str, test: &str) -> RunConfig {
    let step = cargo(dir, &["test", test, "--", "--nocapture"]);
    RunConfig::new(format!("test {test}"), Action::Test, Toolchain::Cargo).step(step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_process::{MockProcessHost, MockRun};

    const METADATA: &str = r#"{"packages":[{"name":"app","targets":[
        {"kind":["bin"],"name":"app"},{"kind":["lib"],"name":"app"},{"kind":["example"],"name":"demo"}]}],
        "target_directory":"C:\\w\\target"}"#;

    #[test]
    fn lists_binaries_examples_and_workspace_actions() {
        let host = MockProcessHost::new().on("cargo metadata", MockRun::ok(METADATA));
        let configs = configs("C:/w", &host).unwrap();
        let names: Vec<&str> = configs.iter().map(|config| config.name.as_str()).collect();
        assert_eq!(names, ["app", "demo (example)", "cargo build", "cargo check", "cargo test"]);
        assert_eq!(configs[0].steps[0].display(), "cargo build --package app --bin app");
        assert!(configs[0].program.as_deref().unwrap().starts_with("C:/w/target/debug/app"));
        assert!(configs[1].program.as_deref().unwrap().contains("/debug/examples/demo"));
    }

    #[test]
    fn reports_a_failing_cargo() {
        let host = MockProcessHost::new().on("cargo metadata", MockRun::failing("error: no manifest", 101));
        assert_eq!(configs("C:/w", &host).unwrap_err(), "cargo metadata failed: error: no manifest");
    }
}
