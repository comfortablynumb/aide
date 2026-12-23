use crate::config::{Action, RunConfig, Toolchain};
use aide_process::CommandSpec;
use aide_workspace::FileSystem;
use serde_json::Value;

const BUILD_DIR: &str = "build/aide";
const QUERY: &str = ".cmake/api/v1/query/codemodel-v2";
const REPLY: &str = ".cmake/api/v1/reply";

/// Configurations of the CMake project at `dir`. Executables are known
/// once CMake has configured the build tree (the File API reply exists).
pub fn configs(dir: &str, fs: &dyn FileSystem) -> Vec<RunConfig> {
    let build_dir = format!("{dir}/{BUILD_DIR}");
    let configure = CommandSpec::new("cmake").args(["-S", ".", "-B", BUILD_DIR, "-DCMAKE_BUILD_TYPE=Debug", "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON"]).cwd(dir);
    let build = CommandSpec::new("cmake").args(["--build", BUILD_DIR, "--config", "Debug"]).cwd(dir);
    let mut configs = Vec::new();

    for Executable { name, program, sources } in executables(dir, &build_dir, fs) {
        let mut config = RunConfig::new(name, Action::Run, Toolchain::CMake).step(configure.clone()).step(build.clone());
        config.steps.push(CommandSpec::new(program.clone()).cwd(dir));
        config.program = Some(program);
        config.source = sources.into_iter().next();
        configs.push(config);
    }

    configs.push(RunConfig::new("cmake build", Action::Build, Toolchain::CMake).step(configure).step(build));
    let test = CommandSpec::new("ctest").args(["--test-dir", BUILD_DIR, "-C", "Debug", "--output-on-failure"]).cwd(dir);
    configs.push(RunConfig::new("ctest", Action::Test, Toolchain::CMake).step(test));
    configs
}

/// Asks CMake to write the codemodel on its next configure run.
pub fn request_codemodel(dir: &str, fs: &dyn FileSystem) {
    request_codemodel_in(&format!("{dir}/{BUILD_DIR}"), fs);
}

/// The same for the build tree at `build_dir`.
pub(crate) fn request_codemodel_in(build_dir: &str, fs: &dyn FileSystem) {
    if fs.create_dir_all(&format!("{build_dir}/.cmake/api/v1/query")).is_ok() {
        let _ = fs.write(&format!("{build_dir}/{QUERY}"), b"");
    }
}

/// The programs that the build tree at `build_dir` makes.
pub(crate) fn programs_in(dir: &str, build_dir: &str, fs: &dyn FileSystem) -> Vec<String> {
    executables(dir, build_dir, fs).into_iter().map(|executable| executable.program).collect()
}

struct Executable {
    name: String,
    program: String,
    sources: Vec<String>,
}

/// Every executable target in the File API reply.
fn executables(dir: &str, build_dir: &str, fs: &dyn FileSystem) -> Vec<Executable> {
    let reply_dir = format!("{build_dir}/{REPLY}");
    let names = fs.read_dir(&reply_dir).unwrap_or_default();
    let mut found: Vec<Executable> = names
        .iter()
        .filter(|name| name.starts_with("target-") && name.ends_with(".json"))
        .filter_map(|name| fs.read_to_string(&format!("{reply_dir}/{name}")).ok())
        .filter_map(|text| serde_json::from_str::<Value>(&text).ok())
        .filter_map(|target| executable(dir, build_dir, &target))
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found.dedup_by(|a, b| a.name == b.name);
    found
}

fn absolute(base: &str, path: &str) -> String {
    let path = path.replace('\\', "/");

    if path.starts_with('/') || path.chars().nth(1) == Some(':') {
        return path;
    }

    format!("{base}/{path}")
}

fn executable(dir: &str, build_dir: &str, target: &Value) -> Option<Executable> {
    if target["type"].as_str()? != "EXECUTABLE" {
        return None;
    }

    let program = absolute(build_dir, target["artifacts"].as_array()?.first()?["path"].as_str()?);
    let sources = target["sources"].as_array().into_iter().flatten().filter_map(|source| source["path"].as_str()).map(|path| absolute(dir, path)).collect();
    Some(Executable { name: target["name"].as_str()?.to_string(), program, sources })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_workspace::MemoryFs;

    #[test]
    fn offers_build_before_configure_and_executables_after() {
        let fs = MemoryFs::new().with_file("/p/CMakeLists.txt", "");
        let names: Vec<String> = configs("/p", &fs).into_iter().map(|config| config.name).collect();
        assert_eq!(names, ["cmake build", "ctest"]);
        let reply = r#"{"name":"calc","type":"EXECUTABLE","artifacts":[{"path":"Debug/calc.exe"}],"sources":[{"path":"src/calc.c"}]}"#;
        let library = r#"{"name":"core","type":"STATIC_LIBRARY","artifacts":[{"path":"core.lib"}]}"#;
        let fs = fs
            .with_file("/p/build/aide/.cmake/api/v1/reply/target-calc-Debug-1.json", reply)
            .with_file("/p/build/aide/.cmake/api/v1/reply/target-core-Debug-2.json", library);
        let configs = configs("/p", &fs);
        assert_eq!(configs[0].name, "calc");
        assert_eq!(configs[0].program.as_deref(), Some("/p/build/aide/Debug/calc.exe"));
        assert_eq!(configs[0].source.as_deref(), Some("/p/src/calc.c"));
        assert_eq!(configs[0].steps.len(), 3);
    }

    #[test]
    fn writes_the_file_api_query() {
        let fs = MemoryFs::new();
        request_codemodel("/p", &fs);
        assert!(fs.exists("/p/build/aide/.cmake/api/v1/query/codemodel-v2"));
    }
}
