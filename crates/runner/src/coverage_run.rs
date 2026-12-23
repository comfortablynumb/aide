//! Test runs that measure coverage: the commands per language, and how
//! what they leave becomes a report AIDE reads.

use crate::cmake;
use crate::config::Toolchain;
use aide_process::{Captured, CommandSpec, ProcessHost};
use aide_workspace::{file_name_of, FileSystem};
use serde_json::Value;

/// Where Visual Studio keeps the Ninja it comes with.
const VISUAL_STUDIO: &str = "C:/Program Files/Microsoft Visual Studio";
const NINJA: &str = "Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja/ninja.exe";

/// The folder, inside the project, of what coverage runs write.
const FOLDER: &str = ".aide";
const CMAKE_BUILD: &str = "build/aide-coverage";

/// A project whose tests are to be run with coverage.
pub struct CoverageJob<'a> {
    pub toolchain: Toolchain,
    /// The folder with its Cargo.toml, go.mod or CMakeLists.txt.
    pub dir: &'a str,
    pub host: &'a dyn ProcessHost,
    pub fs: &'a dyn FileSystem,
}

const LLVM_TOOLS: [&str; 2] = ["llvm-cov", "llvm-profdata"];

/// How a C project is built for coverage.
enum Counting {
    /// Clang writes profiles that llvm-cov turns into a report.
    Clang,
    /// GCC writes counters that gcov prints.
    Gcc,
}

const NO_LLVM: &str = "coverage for Rust needs cargo-llvm-cov (cargo install cargo-llvm-cov) or the LLVM tools (rustup component add llvm-tools)";
const NO_NINJA: &str = "coverage for C needs Ninja on Windows: the Visual Studio projects CMake makes otherwise cannot use clang";
const NO_C: &str = "coverage for C needs clang with llvm-cov and llvm-profdata, or gcc with gcov; the Microsoft compiler has no such report";

impl CoverageJob<'_> {
    /// Runs the tests and returns the path of the report. Failed tests
    /// still leave one.
    pub fn run(&self) -> Result<String, String> {
        self.fs.create_dir_all(&format!("{}/{FOLDER}", self.dir)).map_err(|error| error.to_string())?;

        match self.toolchain {
            Toolchain::Go => self.go(),
            Toolchain::Cargo => self.cargo(),
            Toolchain::CMake => self.cmake(),
            _ => Err("coverage runs are for Go modules, Cargo packages and CMake projects; for others load an lcov report".to_string()),
        }
    }

    fn has(&self, program: &str) -> bool {
        self.host.find_program(program).is_some()
    }

    fn command(&self, program: &str, args: &[&str]) -> CommandSpec {
        CommandSpec::new(program).args(args.iter().copied()).cwd(self.dir)
    }

    fn capture(&self, spec: &CommandSpec) -> Result<Captured, String> {
        self.host.capture(spec).map_err(|error| error.to_string())
    }

    /// Runs a step that has to succeed.
    fn must(&self, spec: &CommandSpec) -> Result<Captured, String> {
        let output = self.capture(spec)?;

        if output.success() {
            return Ok(output);
        }

        let mut said = output.stderr.lines().chain(output.stdout.lines()).filter(|line| !line.trim().is_empty());
        let error = said.clone().find(|line| line.contains("error")).or(said.next_back()).unwrap_or("no reason given");
        Err(format!("{} failed: {}", spec.program, error.trim()))
    }

    /// Writes an lcov report and returns its path.
    fn save(&self, report: &str) -> Result<String, String> {
        let path = format!("{}/{FOLDER}/lcov.info", self.dir);
        self.fs.write(&path, report.as_bytes()).map_err(|error| error.to_string())?;
        Ok(path)
    }

    /// Removes what the last run left, which would count again.
    fn clear(&self, folder: &str) -> Result<(), String> {
        if self.fs.exists(folder) {
            self.fs.remove(folder).map_err(|error| error.to_string())?;
        }

        self.fs.create_dir_all(folder).map_err(|error| error.to_string())
    }

    fn go(&self) -> Result<String, String> {
        let profile = format!("{}/{FOLDER}/coverage.out", self.dir);
        self.has("go").then_some(()).ok_or("go is not installed")?;
        self.capture(&self.command("go", &["test", &format!("-coverprofile={profile}"), "./..."]))?;
        Ok(profile)
    }

    /// The tools of the toolchain fit it best; others can be too old for
    /// the profiles it writes.
    fn cargo(&self) -> Result<String, String> {
        if let Some(tools) = self.toolchain_tools() {
            return self.cargo_with(&tools);
        }

        if self.has("cargo-llvm-cov") {
            let path = format!("{}/{FOLDER}/lcov.info", self.dir);
            let args = ["llvm-cov", "--workspace", "--ignore-run-fail", "--lcov", "--output-path", &path];
            return self.must(&self.command("cargo", &args)).map(|_| path);
        }

        match LLVM_TOOLS.iter().all(|name| self.has(name)) {
            true => self.cargo_with(&LLVM_TOOLS.map(str::to_string)),
            false => Err(NO_LLVM.to_string()),
        }
    }

    fn cargo_with(&self, tools: &[String; 2]) -> Result<String, String> {
        let folder = format!("{}/target/aide-coverage", self.dir);
        self.clear(&format!("{folder}/profiles"))?;
        let test = |args: &[&str]| {
            let mut spec = self.command("cargo", args);
            // A folder of its own, so that normal builds are kept.
            spec.env.push(("CARGO_TARGET_DIR".into(), folder.clone()));
            spec.env.push(("RUSTFLAGS".into(), "-C instrument-coverage".into()));
            spec.env.push(("LLVM_PROFILE_FILE".into(), format!("{folder}/profiles/%p-%m.profraw")));
            spec
        };
        let built = self.must(&test(&["test", "--workspace", "--tests", "--no-run", "--message-format=json"]))?;
        self.capture(&test(&["test", "--workspace", "--tests", "--no-fail-fast"]))?;
        self.export(tools, (&folder, &test_programs(&built.stdout)))
    }

    /// The LLVM tools of the Rust toolchain, when its component was added.
    fn toolchain_tools(&self) -> Option<[String; 2]> {
        let sysroot = self.capture(&self.command("rustc", &["--print", "sysroot"])).ok()?.stdout.trim().replace('\\', "/");
        let target = host_of(&self.capture(&self.command("rustc", &["-vV"])).ok()?.stdout)?;
        let tools = LLVM_TOOLS.map(|name| format!("{sysroot}/lib/rustlib/{target}/bin/{name}{}", std::env::consts::EXE_SUFFIX));
        tools.iter().all(|tool| self.fs.is_file(tool)).then_some(tools)
    }

    /// Turns the profiles in `folder` into a report about `programs`.
    fn export(&self, [cov, profdata]: &[String; 2], (folder, programs): (&str, &[String])) -> Result<String, String> {
        let [first, rest @ ..] = programs else {
            return Err("the project has no tests to measure".to_string());
        };
        let merged = format!("{folder}/tests.profdata");
        self.must(&self.command(profdata, &["merge", "-sparse", &format!("{folder}/profiles"), "-o", &merged]))?;
        let mut spec = self.command(cov, &["export", "-format=lcov", "-instr-profile", &merged, first]);
        spec.args.extend(rest.iter().flat_map(|program| ["-object".to_string(), program.clone()]));
        // Libraries are not the project's code.
        spec.args.push("-ignore-filename-regex=[/\\\\](\\.cargo|\\.rustup|rustc)[/\\\\]".to_string());
        self.save(&self.must(&spec)?.stdout)
    }

    fn cmake(&self) -> Result<String, String> {
        let clang = ["clang", "llvm-cov", "llvm-profdata"].iter().all(|program| self.has(program));
        let counting = match () {
            _ if clang => Counting::Clang,
            _ if self.has("gcc") && self.has("gcov") => Counting::Gcc,
            _ => return Err(NO_C.to_string()),
        };
        cmake::request_codemodel_in(&format!("{}/{CMAKE_BUILD}", self.dir), self.fs);
        let ninja = self.ninja();

        if cfg!(windows) && ninja.is_none() {
            return Err(NO_NINJA.to_string());
        }

        self.must(&self.configure(&counting, ninja))?;
        self.must(&self.command("cmake", &["--build", CMAKE_BUILD]))?;
        let folder = format!("{}/{CMAKE_BUILD}", self.dir);
        self.clear(&format!("{folder}/profiles"))?;
        self.remove_counters(&folder);
        let mut tests = self.command("ctest", &["--test-dir", CMAKE_BUILD]);
        tests.env.push(("LLVM_PROFILE_FILE".into(), format!("{folder}/profiles/%p-%m.profraw")));
        self.capture(&tests)?;

        match counting {
            Counting::Clang => self.export(&LLVM_TOOLS.map(str::to_string), (&folder, &self.tested_programs(&folder))),
            Counting::Gcc => self.gcov(&folder),
        }
    }

    /// The programs of the project that its tests run. Others would count
    /// as covered where they have a function like one that ran.
    fn tested_programs(&self, folder: &str) -> Vec<String> {
        let listed = self.capture(&self.command("ctest", &["--test-dir", CMAKE_BUILD, "--show-only=json-v1"])).map(|output| output.stdout);
        let started = commands_of_tests(&listed.unwrap_or_default());
        let built = cmake::programs_in(self.dir, folder, self.fs);
        built.into_iter().filter(|program| started.contains(program) && self.fs.is_file(program)).collect()
    }

    /// The Ninja to build with: the installed one, or that of Visual
    /// Studio.
    fn ninja(&self) -> Option<String> {
        let editions = |year: String| self.fs.read_dir(&year).unwrap_or_default().into_iter().map(move |edition| format!("{year}/{edition}/{NINJA}"));
        let studios = || self.fs.read_dir(VISUAL_STUDIO).unwrap_or_default().into_iter().map(|year| format!("{VISUAL_STUDIO}/{year}")).flat_map(editions);
        self.host.find_program("ninja").or_else(|| studios().find(|ninja| self.fs.is_file(ninja)))
    }

    /// Configures a build tree of its own with the compiler that counts.
    fn configure(&self, counting: &Counting, ninja: Option<String>) -> CommandSpec {
        let (c, cpp, flags) = match counting {
            Counting::Clang => ("clang", "clang++", "-fprofile-instr-generate -fcoverage-mapping -g -O0"),
            Counting::Gcc => ("gcc", "g++", "--coverage -g -O0"),
        };
        let mut spec = self.command("cmake", &["-S", ".", "-B", CMAKE_BUILD, "-DCMAKE_BUILD_TYPE=Debug"]);
        spec.args.extend([format!("-DCMAKE_C_COMPILER={c}"), format!("-DCMAKE_CXX_COMPILER={cpp}")]);
        spec.args.extend([format!("-DCMAKE_C_FLAGS={flags}"), format!("-DCMAKE_CXX_FLAGS={flags}")]);

        // The projects of Visual Studio, CMake's choice on Windows, take
        // no other compiler.
        if let Some(ninja) = ninja {
            spec.args.extend(["-G".to_string(), "Ninja".to_string(), format!("-DCMAKE_MAKE_PROGRAM={}", ninja.replace('\\', "/"))]);
        }

        spec
    }

    /// Every file below `folder` with this extension.
    fn files_with(&self, folder: &str, extension: &str) -> Vec<String> {
        let (mut found, mut folders) = (Vec::new(), vec![folder.to_string()]);

        while let Some(folder) = folders.pop() {
            for name in self.fs.read_dir(&folder).unwrap_or_default() {
                let path = format!("{folder}/{name}");

                if name.ends_with(extension) {
                    found.push(path);
                } else if !self.fs.is_file(&path) {
                    folders.push(path);
                }
            }
        }

        found
    }

    fn remove_counters(&self, folder: &str) {
        for file in self.files_with(folder, ".gcda") {
            let _ = self.fs.remove(&file);
        }
    }

    fn gcov(&self, folder: &str) -> Result<String, String> {
        let counters = self.files_with(folder, ".gcda");

        if counters.is_empty() {
            return Err("the tests left no coverage; does CMakeLists.txt have enable_testing() and add_test()?".to_string());
        }

        let mut spec = self.command("gcov", &["--stdout"]);
        spec.args.extend(counters);
        let report = lcov_of_gcov(&self.must(&spec)?.stdout, self.dir);
        self.save(&report)
    }
}

/// `host: x86_64-unknown-linux-gnu` in the output of `rustc -vV`.
fn host_of(version: &str) -> Option<String> {
    version.lines().find_map(|line| line.strip_prefix("host: ")).map(str::to_string)
}

/// The test programs in cargo's JSON messages.
fn test_programs(messages: &str) -> Vec<String> {
    let program = |line: &str| serde_json::from_str::<Value>(line).ok()?.get("executable")?.as_str().map(|path| path.replace('\\', "/"));
    messages.lines().filter_map(program).collect()
}

/// The programs in ctest's list of tests, which may be wrapped in others.
fn commands_of_tests(listing: &str) -> Vec<String> {
    let listing: Value = serde_json::from_str(listing).unwrap_or_default();
    let words = listing["tests"].as_array().into_iter().flatten().filter_map(|test| test["command"].as_array()).flatten();
    words.filter_map(Value::as_str).map(|word| word.replace('\\', "/")).collect()
}

/// gcov's listing (`count:line:text`) as an lcov report of the files that
/// belong to the project in `dir`.
fn lcov_of_gcov(listing: &str, dir: &str) -> String {
    let mut report = String::new();
    let mut wanted = false;

    for line in listing.lines() {
        let mut parts = line.splitn(3, ':').map(str::trim);
        let (Some(count), Some(number), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };

        if let Some(path) = text.strip_prefix("Source:").filter(|_| number == "0") {
            let path = path.replace('\\', "/");
            let absolute = path.starts_with('/') || path.chars().nth(1) == Some(':');
            wanted = !absolute || path.starts_with(&format!("{dir}/"));

            if wanted {
                report.push_str(&format!("SF:{path}\n"));
            }
        } else if let Some(hits) = gcov_count(count).filter(|_| wanted && number != "0") {
            report.push_str(&format!("DA:{number},{hits}\n"));
        }
    }

    report
}

/// How often a line ran; `None` for lines without code. A star marks
/// lines some part of which never ran.
fn gcov_count(count: &str) -> Option<u64> {
    match count.trim_end_matches('*') {
        "-" => None,
        "#####" | "=====" => Some(0),
        count => count.parse().ok(),
    }
}

/// Names the kind of project for messages.
pub fn coverage_subject(toolchain: Toolchain, dir: &str) -> String {
    let kind = match toolchain {
        Toolchain::Go => "Go",
        Toolchain::Cargo => "Rust",
        _ => "C / C++",
    };
    format!("{kind} tests of {}", file_name_of(dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    fn run(toolchain: Toolchain, host: &MockProcessHost, fs: &MemoryFs) -> Result<String, String> {
        CoverageJob { toolchain, dir: "/w", host, fs }.run()
    }

    #[test]
    fn rust_uses_cargo_llvm_cov_when_it_is_there() {
        let host = MockProcessHost::new().installed("cargo-llvm-cov").on("cargo llvm-cov", MockRun::ok(""));
        assert_eq!(run(Toolchain::Cargo, &host, &MemoryFs::new()).unwrap(), "/w/.aide/lcov.info");
        assert_eq!(run(Toolchain::Cargo, &MockProcessHost::new(), &MemoryFs::new()).unwrap_err(), NO_LLVM);
    }

    #[test]
    fn rust_is_measured_with_the_tools_of_the_toolchain_alone() {
        let bin = |name: &str| format!("/rust/lib/rustlib/x-y/bin/{name}{}", std::env::consts::EXE_SUFFIX);
        let fs =
            MemoryFs::new().with_file(&bin("llvm-cov"), "").with_file(&bin("llvm-profdata"), "").with_file("/w/target/aide-coverage/profiles/old.profraw", "");
        let messages = "{\"reason\":\"compiler-artifact\",\"executable\":\"C:\\\\t\\\\a.exe\"}\n{\"executable\":null}\n{\"executable\":\"/t/b\"}\n";
        let host = MockProcessHost::new()
            .on("rustc --print sysroot", MockRun::ok("/rust\n"))
            .on("rustc -vV", MockRun::ok("rustc 1.0\nhost: x-y\n"))
            .on("cargo test --workspace --tests --no-run", MockRun::ok(messages))
            .on("cargo test --workspace --tests --no-fail-fast", MockRun::failing("one failed", 101))
            .on(&format!("{} merge", bin("llvm-profdata")), MockRun::ok(""))
            .on(&format!("{} export", bin("llvm-cov")), MockRun::ok("SF:/w/src/a.rs\nDA:1,2\n"));
        let report = run(Toolchain::Cargo, &host, &fs).unwrap();
        assert_eq!(fs.read_to_string(&report).unwrap(), "SF:/w/src/a.rs\nDA:1,2\n");
        assert!(!fs.exists("/w/target/aide-coverage/profiles/old.profraw"), "what an earlier run counted is gone");
        let export = host.displayed_runs().pop().unwrap();
        assert!(export.contains("tests.profdata C:/t/a.exe -object /t/b -ignore"), "{export}");
    }

    #[test]
    fn c_is_measured_with_gcov_where_clang_is_missing() {
        let listing = "        -:    0:Source:/w/calc.c\n        5:    1:int add() {\n    #####:    2:  dead();\n       3*:    3:  x();\n        -:    4:\n        -:    0:Source:/usr/include/x.h\n        9:    1:int y;\n";
        let fs = MemoryFs::new().with_file("/w/build/aide-coverage/CMakeFiles/t.dir/calc.c.gcda", "");
        let base = || MockProcessHost::new().installed("ninja").on("cmake", MockRun::ok("")).on("gcov", MockRun::ok(listing)).on("ctest", MockRun::ok(""));
        let error = run(Toolchain::CMake, &base().installed("gcc").installed("gcov"), &fs).unwrap_err();
        assert!(error.contains("left no coverage"), "the counters of an earlier run are not taken for new ones: {error}");
        assert_eq!(run(Toolchain::CMake, &base(), &fs).unwrap_err(), NO_C);
        assert_eq!(lcov_of_gcov(listing, "/w"), "SF:/w/calc.c\nDA:1,5\nDA:2,0\nDA:3,3\n");
    }

    #[test]
    fn only_programs_that_are_tests_are_measured() {
        let listing = r#"{"tests":[{"command":["C:\\w\\t_ok.exe","--fast"],"name":"ok"},{"name":"not built"}]}"#;
        assert_eq!(commands_of_tests(listing), ["C:/w/t_ok.exe", "--fast"]);
        assert!(commands_of_tests("no json").is_empty());
    }

    #[test]
    fn a_failed_build_says_why() {
        let host = ["clang", "llvm-cov", "llvm-profdata", "ninja"].iter().fold(MockProcessHost::new(), |host, name| host.installed(name));
        let host = host.on("cmake -S", MockRun::ok("")).on("cmake --build", MockRun::failing("ninja: stopped\ncalc.c:2: error: no such thing\n", 1));
        assert_eq!(run(Toolchain::CMake, &host, &MemoryFs::new()).unwrap_err(), "cmake failed: calc.c:2: error: no such thing");
        assert!(host.displayed_runs()[0].contains("-G Ninja"));
        assert!(run(Toolchain::Make, &host, &MemoryFs::new()).is_err());
    }
}
