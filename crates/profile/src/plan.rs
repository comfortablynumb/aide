//! What has to change in a configuration to measure it, and how the
//! result is read.

use crate::model::Profile;
use crate::sampler::Sampler;
use crate::{apple, perf, pprof};
use aide_process::{CommandSpec, ProcessHost};
use aide_runner::{Action, RunConfig, Toolchain};
use aide_workspace::{file_name_of, normalize_path, parent_of, FileSystem};

/// The way a program is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// The profiler in Go's library.
    Go,
    /// `perf`, on Linux.
    Perf,
    /// `sample`, on macOS.
    Apple,
    /// AIDE's own sampler, on Windows.
    Own,
}

impl Method {
    /// What this system has for programs that are not written in Go.
    pub fn of_system() -> Self {
        match std::env::consts::OS {
            "windows" => Method::Own,
            "macos" => Method::Apple,
            _ => Method::Perf,
        }
    }
}

/// A configuration made ready to be measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub config: RunConfig,
    pub method: Method,
    /// Where the profiler writes.
    folder: String,
}

/// The build Cargo makes for this: as fast as the released program, but
/// with the lines of its code, in a folder of its own.
const CARGO_PROFILE: [&str; 6] =
    ["--profile", "profiling", "--config", "profile.profiling.inherits=\"release\"", "--config", "profile.profiling.debug=\"line-tables-only\""];

fn is_tool(step: &CommandSpec, tool: &str, verbs: &[&str]) -> bool {
    let program = file_name_of(&step.program).trim_end_matches(".exe").to_string();
    program == tool && step.args.first().is_some_and(|verb| verbs.contains(&verb.as_str()))
}

/// The package or file a `go build` or `go run` is about.
fn go_source(step: &CommandSpec) -> String {
    let mut rest = step.args.iter().skip(1);
    let mut target = ".";

    while let Some(arg) = rest.next() {
        if matches!(arg.as_str(), "-o" | "-tags" | "-ldflags" | "-gcflags" | "-mod" | "-p") {
            rest.next();
        } else if !arg.starts_with('-') {
            target = arg;
            break;
        }
    }

    let cwd = step.cwd.as_deref().unwrap_or(".");
    normalize_path(&if target.starts_with('/') || target.get(1..2) == Some(":") { target.to_string() } else { format!("{cwd}/{target}") })
}

fn plan_go(mut config: RunConfig, folder: String, fs: &dyn FileSystem) -> Result<Plan, String> {
    let steps = config.steps.iter_mut().filter(|step| is_tool(step, "go", &["build", "run"]));

    for step in steps {
        let source = config.source.clone().unwrap_or_else(|| go_source(step));
        let overlay = pprof::write_overlay(fs, &source, &folder)?;
        // What is measured is built the way it is released.
        step.args.retain(|arg| arg != "-gcflags=all=-N -l");
        step.args.splice(1..1, ["-overlay".to_string(), overlay]);
    }

    if let Some(program) = config.steps.last_mut() {
        program.env.push((pprof::FOLDER_VARIABLE.to_string(), folder.clone()));
    }

    Ok(Plan { config, method: Method::Go, folder })
}

/// Builds with [`CARGO_PROFILE`] and starts what that writes.
fn plan_cargo(config: &mut RunConfig) {
    let Some((program, builds)) = config.steps.split_last_mut() else {
        return;
    };
    let Some(build) = builds.iter_mut().find(|step| is_tool(step, "cargo", &["build"])) else {
        return;
    };
    let moved = |path: &str| {
        ["debug", "release"].iter().find_map(|kind| path.rsplit_once(&format!("/{kind}/")).map(|(before, after)| format!("{before}/profiling/{after}")))
    };
    let Some(path) = moved(&program.program.replace('\\', "/")) else {
        return;
    };
    build.args.retain(|arg| arg != "--release" && arg != "-r");
    build.args.extend(CARGO_PROFILE.map(str::to_string));
    config.program = Some(path.clone());
    program.program = path;
}

/// A single C or Rust file is built with optimizations, too.
fn plan_single(config: &mut RunConfig) {
    for step in config.steps.iter_mut().filter(|step| step.args.iter().any(|arg| arg == "-g")) {
        step.args.retain(|arg| arg != "-O0");
        let fast = if step.program == "rustc" { "-O" } else { "-O2" };
        step.args.insert(0, fast.to_string());
    }
}

/// Gets `config` ready to be measured with `method`, or with Go's own
/// profiler when it builds a Go program.
pub fn plan(config: &RunConfig, method: Method, fs: &dyn FileSystem) -> Result<Plan, String> {
    let last = config.steps.last().filter(|_| config.action == Action::Run).ok_or("only a configuration that runs a program can be profiled")?;
    let root = config.steps.first().and_then(|step| step.cwd.clone()).or_else(|| parent_of(&last.program).map(str::to_string)).unwrap_or_default();
    let folder = format!("{root}/.aide/profile");

    if config.steps.iter().any(|step| is_tool(step, "go", &["build", "run"])) {
        prepare(fs, &folder)?;
        return plan_go(config.clone(), folder, fs);
    }

    if is_tool(last, "cargo", &["run"]) {
        return Err(format!(
            "{} starts the program through {}, which would be measured instead; choose one that starts the program itself",
            config.name, last.program
        ));
    }

    // AIDE's own sampler writes nothing.
    if method != Method::Own {
        prepare(fs, &folder)?;
    }

    let mut config = config.clone();
    plan_cargo(&mut config);

    if config.toolchain == Toolchain::File {
        plan_single(&mut config);
    }

    if let Some(program) = config.steps.last_mut().filter(|_| method == Method::Perf) {
        *program = perf::recording(program, &format!("{folder}/perf.data"));
    }

    Ok(Plan { config, method, folder })
}

/// Makes the folder, which Git is to ignore, and removes what the last
/// profile left in it.
fn prepare(fs: &dyn FileSystem, folder: &str) -> Result<(), String> {
    fs.create_dir_all(folder).and_then(|()| fs.write(&format!("{folder}/.gitignore"), b"*\n")).map_err(|error| error.to_string())?;
    let written = |name: &String| [".pprof", ".data", ".txt", ".go", ".json"].iter().any(|end| name.ends_with(end));

    for name in fs.read_dir(folder).unwrap_or_default().iter().filter(|name| written(name)) {
        fs.remove(&format!("{folder}/{name}")).map_err(|error| error.to_string())?;
    }

    Ok(())
}

impl Plan {
    /// Whether the program is watched while it runs; other profilers are
    /// asked once it ended.
    pub fn watches(&self) -> bool {
        matches!(self.method, Method::Own | Method::Apple)
    }

    /// Watches the program `pid` until it ends.
    pub fn watch(&self, pid: u32, (host, fs, own): (&dyn ProcessHost, &dyn FileSystem, Option<&dyn Sampler>)) -> Result<Profile, String> {
        match self.method {
            Method::Apple => apple::watch(host, fs, (pid, &format!("{}/sample.txt", self.folder))),
            _ => own.ok_or("programs cannot be profiled on this system yet")?.watch(pid),
        }
    }

    /// Reads what the profiler wrote while the program ran.
    pub fn collect(&self, host: &dyn ProcessHost, fs: &dyn FileSystem) -> Result<Profile, String> {
        match self.method {
            Method::Go => pprof::collect(host, fs, &self.folder),
            _ => perf::collect(host, &format!("{}/perf.data", self.folder)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    #[test]
    fn a_single_file_is_built_with_optimizations() {
        let steps: &[&[&str]] = &[&["clang", "-g", "-O0", "a.c", "-o", "/w/a"], &["/w/a"]];
        let plan = plan(&config(Toolchain::File, steps), Method::Own, &MemoryFs::new()).unwrap();
        assert_eq!(plan.config.steps[0].display(), "clang -O2 -g a.c -o /w/a");
    }

    fn config(toolchain: Toolchain, steps: &[&[&str]]) -> RunConfig {
        let mut config = RunConfig::new("app", Action::Run, toolchain);
        config.steps = steps.iter().map(|step| CommandSpec::new(step[0]).args(step[1..].iter().copied()).cwd("/w")).collect();
        config
    }

    #[test]
    fn a_rust_program_is_built_as_released_with_its_lines() {
        let config = config(Toolchain::Cargo, &[&["cargo", "build", "--bin", "app"], &["/w/target/debug/app.exe", "-x"]]);
        let plan = plan(&config, Method::Own, &MemoryFs::new()).unwrap();
        assert!(plan.config.steps[0].display().starts_with("cargo build --bin app --profile profiling --config"));
        assert_eq!(plan.config.steps[1].display(), "/w/target/profiling/app.exe -x");
        assert!(plan.watches());
        let perf = super::plan(&config, Method::Perf, &MemoryFs::new()).unwrap();
        assert!(perf.config.steps[1].display().ends_with("-o /w/.aide/profile/perf.data -- /w/target/profiling/app.exe -x") && !perf.watches());
    }

    #[test]
    fn a_go_program_gets_an_overlay_and_leaves_profiles() {
        let fs = MemoryFs::new().with_file("/w/cmd/x/main.go", "package main\n\nfunc main() {}\n").with_file("/w/.aide/profile/000.pprof", "old");
        let config = config(Toolchain::Go, &[&["go", "build", "-gcflags=all=-N -l", "-o", "/w/x", "./cmd/x"], &["/w/x"]]);
        let plan = plan(&config, Method::Own, &fs).unwrap();
        assert_eq!(plan.config.steps[0].display(), "go build -overlay /w/.aide/profile/overlay.json -o /w/x ./cmd/x");
        assert_eq!(plan.config.steps[1].env, [("AIDE_PROFILE".to_string(), "/w/.aide/profile".to_string())]);
        assert!(plan.collect(&MockProcessHost::new(), &fs).unwrap_err().contains("left no profile"), "the old one is gone");
        assert_eq!(fs.read_to_string("/w/.aide/profile/.gitignore").unwrap(), "*\n");
        fs.write("/w/.aide/profile/000.pprof", b"new").unwrap();
        let raw = "Samples:\nx\n 1 10000: 1\nLocations\n 1: 0x1 M=1 main.main /w/a.go:1:0 s=1\nMappings\n";
        let host = MockProcessHost::new().on("go tool pprof -raw 000.pprof", MockRun::ok(raw));
        assert_eq!(plan.collect(&host, &fs).unwrap().total(), 10);
    }

    #[test]
    fn what_does_not_start_the_program_itself_is_refused() {
        let through = config(Toolchain::Custom, &[&["cargo", "run"]]);
        assert!(plan(&through, Method::Own, &MemoryFs::new()).unwrap_err().contains("through cargo"));
        let build = RunConfig { action: Action::Build, ..through };
        assert!(plan(&build, Method::Own, &MemoryFs::new()).is_err());
        let c = config(Toolchain::CMake, &[&["cmake", "--build", "b"], &["/w/b/app"]]);
        assert_eq!(plan(&c, Method::Own, &MemoryFs::new()).unwrap().config, c, "others are measured as they are built");
    }
}
