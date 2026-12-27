use crate::config::{Action, RunConfig, Toolchain};
use aide_process::CommandSpec;
use aide_workspace::{extension_of, file_name_of, parent_of};

/// C compilers a single file can be built with, in order of preference.
pub const C_COMPILERS: [&str; 3] = ["clang", "gcc", "cc"];

/// The same for C++.
pub const CPP_COMPILERS: [&str; 3] = ["clang++", "g++", "c++"];

/// Makes a single-file configuration compile with the first compiler that
/// is `installed` where it would use the preferred one for C or C++.
pub fn with_installed_compiler(mut config: RunConfig, installed: impl Fn(&str) -> bool) -> RunConfig {
    for step in &mut config.steps {
        let choices = [C_COMPILERS, CPP_COMPILERS].into_iter().find(|choices| step.program == choices[0]);

        if let Some(compiler) = choices.and_then(|choices| choices.into_iter().find(|name| installed(name))) {
            step.program = compiler.to_string();
        }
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
        "cpp" | "cc" | "cxx" | "c++" => CommandSpec::new("clang++").args(["-g", "-O0", "-Wall", "-std=c++20", file, "-o", &program]),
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
        assert!(with_installed_compiler(config.clone(), |name| name == "gcc").steps[0].display().starts_with("gcc -g -O0 -Wall hello.c"));
        assert_eq!(with_installed_compiler(config, |_| false).steps[0].program, "clang");
        let cpp = with_installed_compiler(single_file_config("/w/hello.cpp").unwrap(), |name| name.starts_with('g'));
        assert!(cpp.steps[0].display().starts_with("g++ -g -O0 -Wall -std=c++20 hello.cpp"));
    }
}
