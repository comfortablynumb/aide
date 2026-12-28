//! How the C and C++ projects are built: the build type or CMake preset,
//! the checks for memory errors, and the flags clangd needs to understand
//! the files. CMake and Make tell those; clangd is shown where they are.

use crate::ide::Ide;
use crate::menu::{ContextMenu, MenuAction, MenuItem};
use crate::run::Message;
use crate::target::Target;
use aide_runner::{dry_run, write_make_commands, BuildOptions, CMakeProject, RunConfig, RunEvent, Session, Stream, Toolchain, Variant, CHECKS, CHECK_SETTINGS};
use aide_runner::{COMMANDS_FILE, MAKE_FLAGS};
use aide_ui::Point;
use aide_workspace::{extension_of, file_name_of, parent_of, relative_to};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

pub(crate) const CLANGD: &str = "clangd";
/// Folders in which people keep a build tree of their own.
const USUAL_TREES: [&str; 4] = ["cmake-build-debug", "cmake-build-release", "out", "builddir"];
const LANGUAGES: [&str; 2] = ["c", "cpp"];

#[derive(Default)]
pub struct CppBuild {
    pub variant: Variant,
    pub sanitize: bool,
    /// The presets of the projects, for the list.
    pub presets: Vec<String>,
    /// Projects that were asked for their flags since the folder opened.
    asked: BTreeSet<String>,
    reading: Option<Session>,
    /// The folder of the flags clangd was started with.
    served: Option<String>,
}

/// Why a tool that was run in the background failed: its last words.
fn reason(lines: &[String]) -> String {
    let telling = lines.iter().find(|line| line.contains("Error") || line.contains("error"));
    telling.or(lines.last()).map(|line| line.trim().to_string()).unwrap_or_default()
}

/// The folder of the sanitizer's library beside a clang on Windows.
fn checks_library(clang: &str, fs: &dyn aide_workspace::FileSystem) -> Option<String> {
    let versions = format!("{}/lib/clang", parent_of(parent_of(&aide_workspace::normalize_path(clang))?)?);
    let mut folders = fs.read_dir(&versions).ok()?.into_iter().map(|version| format!("{versions}/{version}/lib/windows"));
    folders.next_back().map(|folder| folder.replace('/', "\\"))
}

impl Ide {
    pub(crate) fn build_options(&self) -> BuildOptions {
        let build = &self.run.cpp;
        let system = &self.services.system;
        // What the person has set stays as it is.
        let checks = CHECK_SETTINGS.into_iter().filter(|(name, _)| system.env(name).is_none()).map(|(name, value)| (name.to_string(), value.to_string()));
        BuildOptions { variant: build.variant.clone(), sanitize: build.sanitize, path: system.env("PATH").unwrap_or_default(), checks: checks.collect() }
    }

    /// The CMake or Make project a file belongs to: the outermost one, as
    /// the inner ones are parts of it.
    pub(crate) fn cpp_project(&self, path: &str) -> Option<(Toolchain, String)> {
        let markers = self.workspace.as_ref()?.index.project_markers();
        let outermost = |name: &str| {
            let holds = |dir: &&str| path.starts_with(&format!("{dir}/"));
            let folders = markers.iter().filter(|marker| file_name_of(marker) == name).filter_map(|marker| parent_of(marker));
            folders.filter(holds).min_by_key(|dir| dir.len()).map(str::to_string)
        };
        let cmake = outermost("CMakeLists.txt").map(|dir| (Toolchain::CMake, dir));
        cmake.or_else(|| outermost("Makefile").map(|dir| (Toolchain::Make, dir)))
    }

    /// The C or C++ file being worked on: the active one, else any open.
    fn cpp_file(&self) -> Option<String> {
        let is_cpp = |document: &&aide_editor::Document| document.language.as_deref().is_some_and(|language| LANGUAGES.contains(&language));
        let active = self.editors.active_document().filter(is_cpp);
        active.or_else(|| self.editors.documents().find(is_cpp)).and_then(|document| document.path.clone())
    }

    /// The CMake project of the file at hand, else the first there is.
    fn cmake_project(&self) -> Option<String> {
        let own = self.cpp_file().and_then(|path| self.cpp_project(&path)).filter(|(toolchain, _)| *toolchain == Toolchain::CMake);
        let any = || self.run.configs.iter().find(|config| config.toolchain == Toolchain::CMake)?.steps.first()?.cwd.clone();
        own.map(|(_, dir)| dir).or_else(any)
    }

    /// Whether clangd finds the flags of a file by itself: it looks in
    /// every folder above, and in `build` there.
    fn clangd_finds(&self, path: &str, root: &str) -> bool {
        let fs = &self.services.fs;
        let mut folder = parent_of(path);

        while let Some(dir) = folder.filter(|dir| dir.len() >= root.len()) {
            let named = |name: &str| fs.is_file(&format!("{dir}/{name}"));
            let configured = || fs.read_to_string(&format!("{dir}/.clangd")).is_ok_and(|text| text.contains("CompilationDatabase:"));

            if named(COMMANDS_FILE) || named("compile_flags.txt") || named(&format!("build/{COMMANDS_FILE}")) || configured() {
                return true;
            }

            folder = parent_of(dir);
        }

        false
    }

    /// Where the flags of a file are, when clangd has to be told.
    fn flags_folder(&self, path: &str) -> Option<String> {
        let (_, dir) = self.cpp_project(path)?;

        if self.clangd_finds(path, &dir) {
            return None;
        }

        let options = self.build_options();
        // The checks change nothing that clangd has to know.
        let unchecked = BuildOptions { sanitize: false, ..options.clone() };
        let own = [unchecked.folder(), options.folder(), BuildOptions::default().folder(), MAKE_FLAGS.to_string()];
        let folders = own.into_iter().chain(USUAL_TREES.map(str::to_string)).map(|folder| format!("{dir}/{folder}"));
        folders.into_iter().find(|folder| self.services.fs.is_file(&format!("{folder}/{COMMANDS_FILE}")))
    }

    /// The arguments clangd gets besides its own.
    pub(crate) fn clangd_arguments(&mut self) -> Vec<String> {
        self.run.cpp.served = self.cpp_file().and_then(|path| self.flags_folder(&path));
        self.run.cpp.served.iter().map(|folder| format!("--compile-commands-dir={folder}")).collect()
    }

    /// Starts clangd again when the flags are somewhere else now. Changes
    /// of the same file it notices itself.
    pub(crate) fn refresh_flags(&mut self) {
        let wanted = self.cpp_file().and_then(|path| self.flags_folder(&path));

        if wanted.is_some() && wanted != self.run.cpp.served && self.lsp.runs(CLANGD) {
            self.restart_server(CLANGD);
            let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).unwrap_or_default();
            let folder = wanted.unwrap_or_default();
            self.set_status(format!("clangd uses the build flags of {}", relative_to(&folder, &root)));
        }
    }

    fn reads_flags(&self) -> bool {
        self.settings.user.editor.build_flags.unwrap_or(true) && self.settings.project.editor.build_flags.unwrap_or(true)
    }

    /// Asks the project of a file that was opened for its flags, once,
    /// when nobody has them yet.
    pub(crate) fn want_flags(&mut self, path: &str) {
        let Some((toolchain, dir)) = self.cpp_project(path).filter(|_| self.reads_flags()) else {
            return;
        };

        if self.run.cpp.asked.contains(&dir) || self.clangd_finds(path, &dir) || self.flags_folder(path).is_some() {
            return;
        }

        self.run.cpp.asked.insert(dir.clone());
        self.read_flags(toolchain, dir);
    }

    /// The build files changed: the flags may have, too.
    pub(crate) fn build_file_saved(&mut self, path: &str) {
        let name = file_name_of(path);
        let of_build = ["CMakeLists.txt", "CMakePresets.json", "CMakeUserPresets.json", "Makefile"].contains(&name);

        if !(of_build || ["cmake", "mk"].contains(&extension_of(path).as_str())) || !self.reads_flags() {
            return;
        }

        if let Some((toolchain, dir)) = self.cpp_file().and_then(|file| self.cpp_project(&file)).filter(|(_, dir)| path.starts_with(&format!("{dir}/"))) {
            self.read_flags(toolchain, dir);
        }
    }

    /// Runs CMake or Make in the background to learn the flags.
    fn read_flags(&mut self, toolchain: Toolchain, dir: String) {
        let program = if toolchain == Toolchain::CMake { "cmake" } else { "make" };

        if self.run.running.is_some() || self.services.processes.find_program(program).is_none() {
            return;
        }

        let config = if toolchain == Toolchain::CMake { self.configure_config(&dir) } else { dry_run(&dir) };
        self.stop_reading_flags();
        self.set_status(format!("Reading the build flags with {program}\u{2026}"));
        let (lines, fs) = (Arc::new(Mutex::new(Vec::<String>::new())), self.services.fs.clone());
        let (outbox, waker) = (self.run.outbox.clone(), self.waker.clone());
        let sink = Arc::new(move |event| {
            let Ok(mut lines) = lines.lock() else {
                return;
            };
            let result = match event {
                RunEvent::Output { stream: Stream::Info, .. } | RunEvent::Finished { stopped: true, .. } => return,
                RunEvent::Output { line, .. } => return lines.push(line),
                RunEvent::Finished { .. } if toolchain == Toolchain::Make => match write_make_commands(&dir, &lines.join("\n"), fs.as_ref()) {
                    0 => Err(format!("make showed no compiler command: {}", reason(&lines))),
                    _ => Ok(toolchain),
                },
                RunEvent::Finished { code: Some(0), .. } => Ok(toolchain),
                RunEvent::Finished { .. } => Err(format!("cmake failed: {}", reason(&lines))),
            };

            if let Ok(outbox) = outbox.lock() {
                let _ = outbox.send(Message::FlagsRead(result));
            }

            waker();
        });
        self.run.cpp.reading = Some(aide_runner::start(&config, self.services.processes.clone(), sink));
    }

    /// A build needs the tree for itself.
    pub(crate) fn stop_reading_flags(&mut self) {
        if let Some(session) = self.run.cpp.reading.take() {
            session.stop();
        }
    }

    pub(crate) fn flags_read(&mut self, result: Result<Toolchain, String>) {
        self.run.cpp.reading = None;

        match result {
            // The flags are looked for again once its programs are known.
            Ok(Toolchain::CMake) => self.discover_run_configs(),
            Ok(_) => self.refresh_flags(),
            Err(error) => self.set_status(format!("The build flags are not known: {error}")),
        }
    }

    /// The run that makes the build tree of the chosen variant.
    fn configure_config(&self, dir: &str) -> RunConfig {
        let options = self.build_options();
        let project = CMakeProject { dir, options: &options, fs: self.services.fs.as_ref() };
        project.prepare();
        project.configure_config()
    }

    /// Reads the flags now, where the person can watch CMake.
    pub fn read_flags_now(&mut self) -> Result<(), String> {
        if let Some(dir) = self.cmake_project() {
            let config = self.configure_config(&dir);
            self.start_config(config);
            return Ok(());
        }

        let path = self.cpp_file().ok_or("open a C or C++ file first")?;
        let (toolchain, dir) = self.cpp_project(&path).ok_or("the file is in no CMake or Make project")?;
        self.services.processes.find_program("make").ok_or("make is not installed")?;
        self.read_flags(toolchain, dir);
        Ok(())
    }

    /// Builds in another way from now on. CMake makes the tree for it at
    /// once: its programs are not known before.
    pub fn choose_build(&mut self, variant: Variant, sanitize: bool) -> Result<(), String> {
        if matches!(&variant, Variant::Preset(name) if !self.run.cpp.presets.contains(name)) {
            return Err(format!("there is no build type or CMake preset called `{}`", variant.name()));
        }

        (self.run.cpp.variant, self.run.cpp.sanitize) = (variant, sanitize);
        self.save_session();
        let label = self.build_options().label();

        if let Some(dir) = self.cmake_project() {
            let config = self.configure_config(&dir);
            self.start_config(config);
        }

        self.set_status(format!("C and C++ are built as {label}"));
        self.request_redraw();
        Ok(())
    }

    pub fn toggle_checks(&mut self) -> Result<(), String> {
        self.choose_build(self.run.cpp.variant.clone(), !self.run.cpp.sanitize)
    }

    /// The row of the configuration list that leads to the build types.
    pub(crate) fn build_type_row(&self) -> Option<MenuItem> {
        let has_cmake = self.run.configs.iter().any(|config| config.toolchain == Toolchain::CMake);
        let label = format!("Build type: {}...", self.build_options().label());
        has_cmake.then_some(MenuItem { label, action: MenuAction::Command("run.build_type"), separated: false, checked: false })
    }

    /// What the chosen variant adds to the name of a configuration.
    pub(crate) fn build_note(&self, config: &RunConfig) -> String {
        let options = self.build_options();
        let usual = options.variant == Variant::Debug && !options.sanitize;

        if config.toolchain == Toolchain::CMake && !usual {
            format!(" \u{B7} {}", options.label())
        } else {
            String::new()
        }
    }

    /// Opens the list of build types and presets under the selector.
    pub(crate) fn open_build_menu(&mut self) {
        let row = |label: &str, action: MenuAction| MenuItem { label: label.to_string(), action, separated: false, checked: false };
        let choice = |variant: Variant| {
            let checked = variant == self.run.cpp.variant;
            MenuItem { checked, ..row(variant.name(), MenuAction::BuildVariant(variant.clone())) }
        };
        let mut items = vec![row("Build type", MenuAction::Heading)];
        items.extend(Variant::TYPES.map(choice));

        if !self.run.cpp.presets.is_empty() {
            items.push(MenuItem { separated: true, ..row("CMake presets", MenuAction::Heading) });
            items.extend(self.run.cpp.presets.iter().map(|name| choice(Variant::Preset(name.clone()))));
        }

        let checks = row("Check for memory errors (sanitizers)", MenuAction::Command("run.toggle_sanitizers"));
        items.push(MenuItem { separated: true, checked: self.run.cpp.sanitize, ..checks });
        let selector = Target::Command("run.configuration_menu".into());
        let under = self.scene.hits.iter().find(|hit| hit.target == selector).map(|hit| Point::new(hit.rect.x, hit.rect.bottom() + 2.0));
        self.menu = Some(ContextMenu { origin: under.unwrap_or(Point::new((self.size.x - 420.0).max(0.0), 40.0)), items, selected: None });
        self.request_redraw();
    }

    /// Builds a single file with the checks when they are on.
    pub(crate) fn with_checks(&self, mut config: RunConfig) -> RunConfig {
        let clang_or_gcc = config.steps.first().is_some_and(|step| ["clang", "gcc", "cc", "g++", "c++"].iter().any(|name| step.program.starts_with(name)));

        if !self.run.cpp.sanitize || !clang_or_gcc {
            return config;
        }

        let compiler = config.steps[0].program.clone();
        config.steps[0].args.splice(0..0, CHECKS.map(str::to_string));
        let options = self.build_options();
        let library = self.services.processes.find_program(&compiler).filter(|_| cfg!(windows));

        if let Some(program) = config.steps.last_mut() {
            program.env.extend(options.checks);
        }

        if let (Some(folder), Some(program)) = (library.and_then(|clang| checks_library(&clang, self.services.fs.as_ref())), config.steps.last_mut()) {
            program.env.push(("PATH".into(), format!("{folder};{}", options.path)));
        }

        config
    }

    /// Building and running one test of a C++ file.
    pub(crate) fn cpp_test(&self, path: &str, name: &str) -> Option<RunConfig> {
        let (_, dir) = self.cpp_project(path).filter(|(toolchain, _)| *toolchain == Toolchain::CMake)?;
        let text = self.rope_of(path).map(|rope| rope.to_string()).or_else(|| self.services.fs.read_to_string(path).ok())?;
        let options = self.build_options();
        let project = CMakeProject { dir: &dir, options: &options, fs: self.services.fs.as_ref() };
        Some(project.test_config(&aide_runner::OneTest { path, name, filter: aide_lang_c::test_filter(&text, name) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    fn ide(fs: MemoryFs, host: MockProcessHost) -> (Ide, Arc<MockProcessHost>) {
        let host = Arc::new(host);
        let mut services = test_services(fs);
        services.processes = host.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.tick();
        (ide, host)
    }

    fn settle(ide: &mut Ide) {
        for _ in 0..200 {
            ide.tick();
            std::thread::sleep(std::time::Duration::from_millis(1));

            if ide.run.running.is_none() && ide.run.cpp.reading.is_none() {
                return ide.tick();
            }
        }

        panic!("nothing ended");
    }

    fn starts(host: &MockProcessHost) -> Vec<String> {
        host.displayed_runs().into_iter().filter(|run| run.starts_with("clangd")).collect()
    }

    #[test]
    fn a_makefile_is_asked_and_clangd_starts_again_with_the_flags() {
        let fs = MemoryFs::new().with_file("/w/Makefile", "all:\n").with_file("/w/a.c", "int a;").with_file("/w/b.c", "int b;");
        let make = MockRun::ok("cc -DX -c a.c\n");
        let (mut ide, host) = ide(fs, MockProcessHost::new().installed("clangd").installed("make").on("clangd", MockRun::lasting()).on("make --dry-run", make));
        ide.open_file("/w/a.c").unwrap();
        settle(&mut ide);
        assert_eq!(starts(&host).last().unwrap(), "clangd --background-index --compile-commands-dir=/w/.aide/flags");
        ide.open_file("/w/b.c").unwrap();
        settle(&mut ide);
        assert_eq!(host.displayed_runs().iter().filter(|run| run.starts_with("make")).count(), 1, "asked once");
    }

    #[test]
    fn flags_that_clangd_finds_itself_are_left_to_it() {
        let fs = MemoryFs::new().with_file("/w/CMakeLists.txt", "").with_file("/w/src/a.c", "int a;").with_file("/w/build/compile_commands.json", "[]");
        let (mut ide, host) = ide(fs, MockProcessHost::new().installed("clangd").installed("cmake").on("clangd", MockRun::lasting()));
        ide.open_file("/w/src/a.c").unwrap();
        settle(&mut ide);
        assert_eq!(starts(&host), ["clangd --background-index"]);
        assert!(!host.displayed_runs().iter().any(|run| run.starts_with("cmake")));
    }

    #[test]
    fn a_build_type_has_its_own_tree_and_is_remembered() {
        let fs = MemoryFs::new().with_file("/w/CMakeLists.txt", "").with_file("/w/CMakePresets.json", "{}").with_file("/w/lib/CMakeLists.txt", "");
        let presets = MockRun::ok("Available configure presets:\n\n  \"fast\"\n");
        let (mut ide, host) = ide(fs, MockProcessHost::new().installed("cmake").on("cmake --list-presets", presets).on("cmake", MockRun::ok("")));
        assert_eq!(ide.cpp_project("/w/lib/a.c"), Some((Toolchain::CMake, "/w".into())), "a part of the outer project");
        assert!(ide.choose_build(Variant::Preset("slow".into()), false).is_err());
        ide.open_build_menu();
        let labels: Vec<&str> = ide.menu.as_ref().unwrap().items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels[4..7], ["MinSizeRel", "CMake presets", "fast"]);
        ide.choose_build(Variant::Release, true).unwrap();
        settle(&mut ide);
        assert!(host.displayed_runs().iter().any(|run| run.contains("-B build/aide-release-checked")));
        assert_eq!(ide.build_note(ide.run.config("cmake build").unwrap()), " \u{B7} Release, checked");
        ide.open_folder("/w").unwrap();
        assert_eq!((ide.run.cpp.variant.clone(), ide.run.cpp.sanitize), (Variant::Release, true));
    }

    #[test]
    fn a_test_without_result_lines_is_judged_by_how_it_ended() {
        let fs = MemoryFs::new().with_file("/w/CMakeLists.txt", "").with_file("/w/t.cpp", "TEST_CASE(\"adds\") {}\n");
        let (mut ide, _) = ide(fs, MockProcessHost::new().on("cmake", MockRun::ok("")).on("ctest", MockRun::ok("All tests passed\n")));
        let test = ide.cpp_test("/w/t.cpp", "adds").unwrap();
        ide.start_config(RunConfig { program: Some("ctest".into()), ..test });
        settle(&mut ide);
        assert_eq!(ide.run.tests.iter().map(|test| test.name.as_str()).collect::<Vec<_>>(), ["adds"]);
    }

    #[test]
    fn a_single_file_is_built_with_the_checks() {
        let (mut ide, _) = ide(MemoryFs::new().with_file("/w/a.c", "int main() {}"), MockProcessHost::new().installed("gcc"));
        assert!(!ide.single_config("/w/a.c").unwrap().steps[0].display().contains("sanitize"));
        ide.toggle_checks().unwrap();
        assert!(ide.single_config("/w/a.c").unwrap().steps[0].display().starts_with(&format!("gcc {} -g", CHECKS.join(" "))));
    }
}
