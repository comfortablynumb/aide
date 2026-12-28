use crate::build_options::{BuildOptions, Variant};
use crate::cmake_model::Tree;
use crate::config::{Action, RunConfig, Toolchain};
use aide_process::{CommandSpec, ProcessHost};
use aide_workspace::FileSystem;

/// Read by CMake behind every `project()`: turns the checks on for the
/// compiler it found, and notes where their library is on Windows.
const SANITIZE: &str = include_str!("sanitize.cmake");
const SANITIZE_FILE: &str = "aide-sanitize.cmake";
const RUNTIME_FILE: &str = "aide-runtime.txt";
const PRESET_FILES: [&str; 2] = ["CMakePresets.json", "CMakeUserPresets.json"];

/// A CMake project and how it is built.
pub struct CMakeProject<'a> {
    pub dir: &'a str,
    pub options: &'a BuildOptions,
    pub fs: &'a dyn FileSystem,
}

/// A test of a source file, and the arguments that make its program run
/// only this one.
pub struct OneTest<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub filter: Vec<String>,
}

impl CMakeProject<'_> {
    fn tree(&self) -> Tree<'_> {
        let mut tree = Tree { dir: self.dir, folder: format!("{}/{}", self.dir, self.options.folder()), build_type: None, fs: self.fs };
        // Visual Studio does not heed the type a preset asks for: it has to
        // be named for every build.
        tree.build_type = self.options.build_type().map(str::to_string).or_else(|| tree.cached("CMAKE_BUILD_TYPE"));
        tree
    }

    /// `option` and the build type, where it is known.
    fn typed(&self, option: &str) -> Vec<String> {
        self.tree().build_type.into_iter().flat_map(|kind| [option.to_string(), kind]).collect()
    }

    fn command(&self, program: &str, args: &[&str]) -> CommandSpec {
        CommandSpec::new(program).args(args.iter().copied()).cwd(self.dir)
    }

    fn configure(&self) -> CommandSpec {
        let folder = self.options.folder();
        let mut spec = self.command("cmake", &["-S", ".", "-B", &folder, "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON"]);

        match &self.options.variant {
            Variant::Preset(name) => spec.args.extend(["--preset".to_string(), name.clone()]),
            kind => spec.args.push(format!("-DCMAKE_BUILD_TYPE={}", kind.name())),
        }

        if self.options.sanitize {
            spec.args.push(format!("-DCMAKE_PROJECT_INCLUDE={}/{folder}/{SANITIZE_FILE}", self.dir));
        }

        spec
    }

    fn build(&self) -> CommandSpec {
        self.command("cmake", &["--build", &self.options.folder()]).args(self.typed("--config"))
    }

    fn ctest(&self) -> CommandSpec {
        let spec = self.command("ctest", &["--test-dir", &self.options.folder(), "--output-on-failure"]);
        self.checked(spec.args(self.typed("-C")))
    }

    /// Gives a program that checks itself what it needs to start.
    fn checked(&self, mut spec: CommandSpec) -> CommandSpec {
        if !self.options.sanitize {
            return spec;
        }

        let noted = self.fs.read_to_string(&format!("{}/{}/{RUNTIME_FILE}", self.dir, self.options.folder())).unwrap_or_default();

        if !noted.trim().is_empty() {
            spec.env.push(("PATH".into(), format!("{};{}", noted.trim().replace('/', "\\"), self.options.path)));
        }

        spec.env.extend(self.options.checks.iter().cloned());
        spec
    }

    /// Puts the files into the build tree that CMake reads there.
    pub fn prepare(&self) {
        let tree = self.tree();
        tree.request();

        if self.options.sanitize {
            let _ = self.fs.write(&format!("{}/{SANITIZE_FILE}", tree.folder), SANITIZE.as_bytes());
        }
    }

    /// Makes the build tree, which tells how the files are compiled.
    pub fn configure_config(&self) -> RunConfig {
        RunConfig::new("cmake configure", Action::Build, Toolchain::CMake).step(self.configure())
    }

    /// Writes the compiler's commands for the language server where CMake
    /// did not.
    pub fn write_commands(&self) {
        self.tree().write_commands();
    }

    /// Configurations of the project. Executables are known once CMake has
    /// configured the build tree (the File API reply exists).
    pub fn configs(&self) -> Vec<RunConfig> {
        let mut configs = Vec::new();

        for found in self.tree().executables() {
            let mut config = RunConfig::new(found.name, Action::Run, Toolchain::CMake).step(self.configure()).step(self.build());
            config.steps.push(self.checked(CommandSpec::new(found.program.clone()).cwd(self.dir)));
            config.program = Some(found.program);
            config.source = found.sources.into_iter().next();
            configs.push(config);
        }

        configs.push(RunConfig::new("cmake build", Action::Build, Toolchain::CMake).step(self.configure()).step(self.build()));
        configs.push(RunConfig::new("ctest", Action::Test, Toolchain::CMake).step(self.configure()).step(self.build()).step(self.ctest()));
        configs
    }

    /// Builds the program that has the test and runs only that. Where no
    /// program is known to have it, CTest is asked for the name.
    pub fn test_config(&self, test: &OneTest) -> RunConfig {
        let config = RunConfig::new(test.name, Action::Test, Toolchain::CMake).step(self.configure());
        let has_it = self.tree().executables().into_iter().find(|found| found.sources.iter().any(|source| source == test.path));
        let Some(found) = has_it else {
            let mut ctest = self.ctest();
            ctest.args.extend(["-R".to_string(), crate::failed::alternatives(&[test.name])]);
            return config.step(self.build()).step(ctest);
        };
        let build = self.build().args(["--target".to_string(), found.name]);
        let run = CommandSpec::new(found.program.clone()).args(test.filter.clone()).cwd(self.dir);
        let mut config = config.step(build).step(self.checked(run));
        config.program = Some(found.program);
        config
    }

    /// The names of the configure presets that can be used here.
    pub fn presets(&self, host: &dyn ProcessHost) -> Vec<String> {
        if !PRESET_FILES.iter().any(|name| self.fs.is_file(&format!("{}/{name}", self.dir))) {
            return Vec::new();
        }

        let listed = host.capture(&self.command("cmake", &["--list-presets"])).map(|output| output.stdout).unwrap_or_default();
        listed.lines().filter_map(|line| Some(line.trim_start().strip_prefix('"')?.split_once('"')?.0.to_string())).collect()
    }
}

/// Asks CMake to describe the build tree at `folder` when it is made.
pub(crate) fn request_codemodel_in(folder: &str, fs: &dyn FileSystem) {
    Tree { dir: "", folder: folder.to_string(), build_type: None, fs }.request();
}

/// The programs that the build tree at `folder` makes.
pub(crate) fn programs_in(dir: &str, folder: &str, fs: &dyn FileSystem) -> Vec<String> {
    let tree = Tree { dir, folder: folder.to_string(), build_type: Some("Debug".into()), fs };
    tree.executables().into_iter().map(|executable| executable.program).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmake_model::tests::with_reply;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    fn shown(config: &RunConfig) -> Vec<String> {
        config.steps.iter().map(CommandSpec::display).collect()
    }

    #[test]
    fn offers_build_before_configure_and_executables_after() {
        let options = BuildOptions::default();
        let fs = MemoryFs::new().with_file("/p/CMakeLists.txt", "");
        let names: Vec<String> = CMakeProject { dir: "/p", options: &options, fs: &fs }.configs().into_iter().map(|config| config.name).collect();
        assert_eq!(names, ["cmake build", "ctest"]);
        let fs = with_reply(fs, "/p/build/aide");
        let configs = CMakeProject { dir: "/p", options: &options, fs: &fs }.configs();
        assert_eq!(configs[0].name, "calc");
        assert_eq!(configs[0].program.as_deref(), Some("/p/build/aide/Debug/calc.exe"));
        assert_eq!(configs[0].source.as_deref(), Some("/p/src/calc.c"));
        assert_eq!(configs[0].steps.len(), 3);
    }

    #[test]
    fn writes_the_file_api_query() {
        let (fs, options) = (MemoryFs::new(), BuildOptions::default());
        CMakeProject { dir: "/p", options: &options, fs: &fs }.prepare();
        assert!(fs.exists("/p/build/aide/.cmake/api/v1/query/codemodel-v2"));
    }

    #[test]
    fn presets_and_build_types_have_their_own_commands() {
        let options = |name: &str| BuildOptions { variant: Variant::from_name(name), ..Default::default() };
        let fs = MemoryFs::new().with_file("/p/CMakePresets.json", "{}");
        let steps = |name: &str| shown(&CMakeProject { dir: "/p", options: &options(name), fs: &fs }.configs()[0]);
        assert_eq!(
            steps("Release"),
            [
                "cmake -S . -B build/aide-release -DCMAKE_EXPORT_COMPILE_COMMANDS=ON -DCMAKE_BUILD_TYPE=Release",
                "cmake --build build/aide-release --config Release"
            ]
        );
        assert_eq!(
            steps("fast"),
            ["cmake -S . -B build/aide-preset-fast -DCMAKE_EXPORT_COMPILE_COMMANDS=ON --preset fast", "cmake --build build/aide-preset-fast"]
        );
        let fs = fs.with_file("/p/build/aide-preset-fast/CMakeCache.txt", "CMAKE_BUILD_TYPE:STRING=Release\n");
        let build = shown(&CMakeProject { dir: "/p", options: &options("fast"), fs: &fs }.configs()[0]).remove(1);
        assert_eq!(build, "cmake --build build/aide-preset-fast --config Release", "known once the tree is made");
        let host = MockProcessHost::new().on("cmake --list-presets", MockRun::ok("Available configure presets:\n\n  \"fast\"   - Fast build\n  \"strict\"\n"));
        let options = options("Debug");
        assert_eq!(CMakeProject { dir: "/p", options: &options, fs: &fs }.presets(&host), ["fast", "strict"]);
        assert!(CMakeProject { dir: "/q", options: &options, fs: &fs }.presets(&host).is_empty());
    }

    #[test]
    fn a_checked_program_finds_its_library() {
        let options = BuildOptions { sanitize: true, path: "C:\\bin".into(), ..Default::default() };
        let fs = with_reply(MemoryFs::new(), "/p/build/aide-checked").with_file("/p/build/aide-checked/aide-runtime.txt", "C:/vc/bin\n");
        let project = CMakeProject { dir: "/p", options: &options, fs: &fs };
        project.prepare();
        assert!(fs.is_file("/p/build/aide-checked/aide-sanitize.cmake"));
        let calc = &project.configs()[0];
        assert!(shown(calc)[0].ends_with("-DCMAKE_PROJECT_INCLUDE=/p/build/aide-checked/aide-sanitize.cmake"));
        assert_eq!(calc.steps[2].env[0], ("PATH".to_string(), "C:\\vc\\bin;C:\\bin".to_string()));
    }

    #[test]
    fn a_single_test_runs_in_the_program_that_has_it() {
        let options = BuildOptions::default();
        let fs = with_reply(MemoryFs::new(), "/p/build/aide");
        let project = CMakeProject { dir: "/p", options: &options, fs: &fs };
        let test = |path| OneTest { path, name: "Sum.adds", filter: vec!["--gtest_filter=Sum.adds".to_string()] };
        let found = project.test_config(&test("/p/src/more.c"));
        assert_eq!(shown(&found)[1..], ["cmake --build build/aide --config Debug --target calc", "/p/build/aide/Debug/calc.exe --gtest_filter=Sum.adds"]);
        assert_eq!(found.program.as_deref(), Some("/p/build/aide/Debug/calc.exe"));
        let unknown = project.test_config(&test("/p/src/new.c"));
        assert_eq!(shown(&unknown)[2], "ctest --test-dir build/aide --output-on-failure -C Debug -R ^(Sum\\.adds)$");
    }
}
