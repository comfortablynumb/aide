use crate::config::{Action, RunConfig, Toolchain};
use aide_process::{CommandSpec, ProcessHost};
use aide_workspace::{file_name_of, relative_to};
use serde_json::Value;

/// Configurations of the Go module rooted at `dir`.
pub fn configs(dir: &str, host: &dyn ProcessHost) -> Result<Vec<RunConfig>, String> {
    let spec = CommandSpec::new("go").args(["list", "-json=Dir,Name,ImportPath", "./..."]).cwd(dir);
    let captured = host.capture(&spec).map_err(|error| error.to_string())?;

    if !captured.success() {
        return Err(format!("go list failed: {}", captured.stderr.lines().next().unwrap_or("unknown error")));
    }

    let mut configs: Vec<RunConfig> = packages(&captured.stdout).iter().filter_map(|package| runnable(dir, package)).collect();
    let go = |args: &[&str]| CommandSpec::new("go").args(args.iter().copied()).cwd(dir);
    configs.push(RunConfig::new("go build", Action::Build, Toolchain::Go).step(go(&["build", "./..."])));
    configs.push(RunConfig::new("go vet", Action::Build, Toolchain::Go).step(go(&["vet", "./..."])));
    configs.push(RunConfig::new("go test", Action::Test, Toolchain::Go).step(go(&["test", "-v", "./..."])));
    Ok(configs)
}

/// `go list -json` prints concatenated JSON objects, not an array.
fn packages(output: &str) -> Vec<Value> {
    serde_json::Deserializer::from_str(output).into_iter::<Value>().flatten().collect()
}

fn runnable(dir: &str, package: &Value) -> Option<RunConfig> {
    if package["Name"].as_str()? != "main" {
        return None;
    }

    let package_dir = package["Dir"].as_str()?.replace('\\', "/");
    let relative = relative_to(&package_dir, dir);
    let name = if relative.is_empty() || relative == package_dir { file_name_of(dir) } else { file_name_of(relative) };
    let target = if relative.is_empty() || relative == package_dir { ".".to_string() } else { format!("./{relative}") };
    let program = format!("{dir}/.aide/bin/{name}{}", std::env::consts::EXE_SUFFIX);
    let build = CommandSpec::new("go").args(["build", "-gcflags=all=-N -l", "-o", &program, &target]).cwd(dir);
    let mut config = RunConfig::new(format!("go run {target}"), Action::Run, Toolchain::Go).step(build);
    config.steps.push(CommandSpec::new(program.clone()).cwd(dir));
    config.program = Some(program);
    config.source = Some(package_dir);
    Some(config)
}

/// A configuration running one test function in the package at `package_dir`.
pub fn test_config(package_dir: &str, test: &str) -> RunConfig {
    let step = CommandSpec::new("go").args(["test", "-v", "-run", &format!("^{test}$"), "."]).cwd(package_dir);
    RunConfig::new(format!("test {test}"), Action::Test, Toolchain::Go).step(step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_process::{MockProcessHost, MockRun};

    #[test]
    fn lists_main_packages() {
        let listing =
            "{\"Dir\":\"C:\\\\w\",\"Name\":\"main\"}\n{\"Dir\":\"C:\\\\w\\\\cmd\\\\tool\",\"Name\":\"main\"}\n{\"Dir\":\"C:\\\\w\\\\lib\",\"Name\":\"lib\"}";
        let host = MockProcessHost::new().on("go list", MockRun::ok(listing));
        let configs = configs("C:/w", &host).unwrap();
        let names: Vec<&str> = configs.iter().map(|config| config.name.as_str()).collect();
        assert_eq!(names, ["go run .", "go run ./cmd/tool", "go build", "go vet", "go test"]);
        assert!(configs[1].program.as_deref().unwrap().starts_with("C:/w/.aide/bin/tool"));
        assert_eq!(test_config("C:/w/lib", "TestAdd").steps[0].display(), "go test -v -run ^TestAdd$ .");
    }
}
