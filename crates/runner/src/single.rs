use crate::config::{Action, RunConfig, Toolchain};
use aide_process::CommandSpec;
use aide_workspace::{extension_of, file_name_of, parent_of};

/// C compilers a single file can be built with, in order of preference.
pub const C_COMPILERS: [&str; 3] = ["clang", "gcc", "cc"];

/// Makes a single-file configuration compile with `compiler` where it
/// would use the preferred C compiler.
pub fn with_c_compiler(mut config: RunConfig, compiler: &str) -> RunConfig {
    for step in config.steps.iter_mut().filter(|step| step.program == C_COMPILERS[0]) {
        step.program = compiler.to_string();
    }

    config
}

/// A configuration that compiles and runs one source file with no project
/// around it. `None` for file types that cannot run on their own.
pub fn single_file_config(path: &str) -> Option<RunConfig> {
    let dir = parent_of(path)?;
    let file = file_name_of(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let program = format!("{dir}/.aide/bin/{stem}{}", std::env::consts::EXE_SUFFIX);
    let build = match extension_of(path).as_str() {
        "c" => CommandSpec::new("clang").args(["-g", "-O0", "-Wall", file, "-o", &program]),
        "rs" => CommandSpec::new("rustc").args(["-g", file, "-o", &program]),
        "go" => CommandSpec::new("go").args(["build", "-gcflags=all=-N -l", "-o", &program, file]),
        _ => return None,
    };
    // The debugger for Go is another one.
    let toolchain = if build.program == "go" { Toolchain::Go } else { Toolchain::File };
    let mut config = RunConfig::new(file, Action::Run, toolchain).step(build.cwd(dir));
    config.steps.push(CommandSpec::new(program.clone()).cwd(dir));
    config.program = Some(program);
    config.source = Some(path.to_string());
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_then_runs_a_c_file() {
        let config = single_file_config("/w/hello.c").unwrap();
        assert!(config.steps[0].display().starts_with("clang -g -O0 -Wall hello.c -o /w/.aide/bin/hello"));
        assert_eq!(config.steps[1].cwd.as_deref(), Some("/w"));
        assert!(single_file_config("/w/notes.md").is_none());
        assert_eq!((config.toolchain, single_file_config("/w/a.go").unwrap().toolchain), (Toolchain::File, Toolchain::Go));
        assert!(with_c_compiler(config, "gcc").steps[0].display().starts_with("gcc -g -O0 -Wall hello.c"));
    }
}
