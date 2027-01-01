use crate::build_options::{BuildOptions, Variant};
use crate::cmake::CMakeProject;
use crate::config::{Action, RunConfig, Toolchain};
use crate::local::Surroundings;
use crate::{cargo, golang, projects};
use aide_process::{CommandSpec, ProcessHost};
use aide_workspace::{file_name_of, parent_of, FileSystem};

/// What a workspace offers, plus why some tools could not be asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovery {
    pub configs: Vec<RunConfig>,
    pub warnings: Vec<String>,
    /// The CMake presets the projects have.
    pub presets: Vec<String>,
}

/// The open folder and the files in it that give projects away.
#[derive(Debug, Clone, Copy)]
pub struct ProjectFiles<'a> {
    pub root: &'a str,
    pub markers: &'a [String],
    /// Where the system looks for programs: the variable `PATH`.
    pub search_path: &'a str,
}

/// Detects run configurations from the project marker files of a workspace.
/// Nested markers below an already handled project of the same kind are
/// skipped: a Cargo workspace or Go module lists its own members.
pub fn discover(files: &ProjectFiles, options: &BuildOptions, host: &dyn ProcessHost, fs: &dyn FileSystem) -> Discovery {
    let mut discovery = Discovery::default();
    let mut handled: Vec<(Toolchain, String)> = Vec::new();
    let mut ordered: Vec<&String> = files.markers.iter().collect();
    ordered.sort_by_key(|marker| marker.matches('/').count());

    for marker in &ordered {
        let (Some(dir), Some(toolchain)) = (parent_of(marker), toolchain_of(file_name_of(marker))) else {
            continue;
        };
        let nested = handled.iter().any(|(kind, root)| *kind == toolchain && dir.starts_with(&format!("{root}/")));

        if nested || handled.contains(&(toolchain, dir.to_string())) {
            continue;
        }

        handled.push((toolchain, dir.to_string()));

        if toolchain == Toolchain::CMake {
            add_cmake(&mut discovery, (dir, options), host, fs);
            continue;
        }

        match project_configs(toolchain, dir, host) {
            Ok(configs) => discovery.configs.extend(configs),
            Err(warning) => discovery.warnings.push(warning),
        }
    }

    let around = Surroundings {
        root: files.root,
        find_program: &|name| host.find_program(name),
        exists: &|path| fs.exists(path),
        read: &|path| fs.read_to_string(path).ok(),
        search_path: files.search_path,
    };
    discovery.configs.extend(projects::configs(&ordered, &around));
    discovery
}

fn toolchain_of(marker: &str) -> Option<Toolchain> {
    match marker {
        "Cargo.toml" => Some(Toolchain::Cargo),
        "go.mod" => Some(Toolchain::Go),
        "CMakeLists.txt" => Some(Toolchain::CMake),
        "Makefile" => Some(Toolchain::Make),
        _ => None,
    }
}

fn project_configs(toolchain: Toolchain, dir: &str, host: &dyn ProcessHost) -> Result<Vec<RunConfig>, String> {
    match toolchain {
        Toolchain::Cargo => cargo::configs(dir, host),
        Toolchain::Go => golang::configs(dir, host),
        Toolchain::Make => Ok(vec![RunConfig::new("make", Action::Build, Toolchain::Make).step(CommandSpec::new("make").cwd(dir))]),
        Toolchain::CMake | Toolchain::File | Toolchain::Script | Toolchain::Custom => Ok(Vec::new()),
    }
}

/// The configurations of a CMake project. A preset that is of another
/// project stands for a Debug build here.
fn add_cmake(discovery: &mut Discovery, (dir, options): (&str, &BuildOptions), host: &dyn ProcessHost, fs: &dyn FileSystem) {
    let presets = CMakeProject { dir, options, fs }.presets(host);
    let mut options = options.clone();

    if matches!(&options.variant, Variant::Preset(name) if !presets.contains(name)) {
        options.variant = Variant::Debug;
    }

    let project = CMakeProject { dir, options: &options, fs };
    project.prepare();
    project.write_commands();
    discovery.configs.extend(project.configs());
    let new: Vec<String> = presets.into_iter().filter(|name| !discovery.presets.contains(name)).collect();
    discovery.presets.extend(new);
}

/// A configuration running a single test, for the toolchain owning `dir`.
pub fn test_config(toolchain: Toolchain, dir: &str, test: &str) -> Option<RunConfig> {
    match toolchain {
        Toolchain::Cargo => Some(cargo::test_config(dir, test)),
        Toolchain::Go => Some(golang::test_config(dir, test)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    #[test]
    fn handles_each_project_once_and_collects_warnings() {
        let metadata = r#"{"packages":[{"name":"a","targets":[{"kind":["bin"],"name":"a"}]}],"target_directory":"/w/target"}"#;
        let host = MockProcessHost::new().on("cargo metadata", MockRun::ok(metadata));
        let markers: Vec<String> = ["/w/crates/a/Cargo.toml", "/w/Cargo.toml", "/w/tools/go.mod", "/w/c/Makefile"].iter().map(|m| m.to_string()).collect();
        let discovery = discover(&ProjectFiles { root: "/w", markers: &markers, search_path: "" }, &BuildOptions::default(), &host, &MemoryFs::new());
        let names: Vec<&str> = discovery.configs.iter().map(|config| config.name.as_str()).collect();
        assert_eq!(names, ["a", "cargo build", "cargo check", "cargo test", "make"]);
        assert_eq!(discovery.warnings.len(), 1, "go is not installed in this scenario");
        assert_eq!(host.displayed_runs().iter().filter(|run| run.starts_with("cargo metadata")).count(), 1);
    }
}
