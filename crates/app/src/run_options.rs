//! What the project has to offer the Run Configurations forms: its
//! Cargo packages, programs and features, Go packages, make and CMake
//! targets, and the folders they are in.

use crate::form::Suggestion;
use crate::ide::Ide;
use aide_workspace::{file_name_of, parent_of, relative_to};
use std::collections::BTreeSet;

/// How many files of a kind are read or listed at most.
const LIMIT: usize = 200;
const CWD: &str = "cwd";

/// The suggestions of the fields, by what they are about.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Facts {
    pub packages: Vec<Suggestion>,
    pub bins: Vec<Suggestion>,
    pub features: Vec<Suggestion>,
    pub go_mains: Vec<Suggestion>,
    pub go_packages: Vec<Suggestion>,
    pub make_targets: Vec<Suggestion>,
    pub cmake_targets: Vec<Suggestion>,
    pub build_folders: Vec<Suggestion>,
    pub rust_folders: Vec<Suggestion>,
    pub go_folders: Vec<Suggestion>,
    pub c_folders: Vec<Suggestion>,
}

impl Facts {
    /// The folders that have projects of `language`; for any other, all.
    pub fn folders(&self, language: &str) -> Vec<Suggestion> {
        match language {
            "Rust" => self.rust_folders.clone(),
            "Go" => self.go_folders.clone(),
            "C / C++" => self.c_folders.clone(),
            _ => unique([&self.rust_folders[..], &self.go_folders[..], &self.c_folders[..]].concat()),
        }
    }
}

/// What a `Cargo.toml` says that the forms can offer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub name: Option<String>,
    pub bins: Vec<String>,
    pub features: Vec<String>,
}

pub fn cargo_manifest(text: &str) -> Manifest {
    let Ok(value) = text.parse::<toml::Table>() else {
        return Manifest::default();
    };
    let name = value.get("package").and_then(|package| package.get("name")).and_then(toml::Value::as_str).map(str::to_string);
    let bins = value.get("bin").and_then(toml::Value::as_array).into_iter().flatten();
    let bins = bins.filter_map(|bin| bin.get("name").and_then(toml::Value::as_str).map(str::to_string)).collect();
    let features = value.get("features").and_then(toml::Value::as_table).map(|table| table.keys().cloned().collect()).unwrap_or_default();
    Manifest { name, bins, features }
}

/// The targets a Makefile names: `name:` at the start of a line, not
/// the special ones (`.PHONY`), patterns or variables.
pub fn make_targets(text: &str) -> Vec<String> {
    let named = text.lines().filter_map(|line| line.split_once(':')).filter(|(_, rest)| !rest.starts_with('='));
    let plain = |name: &&str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) && !name.starts_with('.');
    let names = named.map(|(name, _)| name).filter(plain).map(str::to_string);
    let mut seen = BTreeSet::new();
    names.filter(|name| seen.insert(name.clone())).take(LIMIT).collect()
}

/// The programs and libraries a `CMakeLists.txt` adds.
pub fn cmake_targets(text: &str) -> Vec<String> {
    let after = |line: &str| ["add_executable(", "add_library("].iter().find_map(|call| line.trim_start().strip_prefix(call).map(str::to_string));
    let first_word = |rest: String| rest.split(|c: char| c.is_whitespace() || c == ')').find(|word| !word.is_empty()).map(str::to_string);
    text.lines().filter_map(after).filter_map(first_word).filter(|name| !name.contains('$')).collect()
}

/// Without repeats, those of the project folder first, then by name.
fn unique(mut suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
    let mut seen = BTreeSet::new();
    suggestions.sort_by(|a, b| (&a.fills, &a.value).cmp(&(&b.fills, &b.value)));
    suggestions.retain(|suggestion| seen.insert((suggestion.value.clone(), suggestion.fills.clone())));
    suggestions.truncate(LIMIT);
    suggestions
}

fn folder(path: &str) -> &str {
    parent_of(path).unwrap_or_default()
}

/// How a folder of the project is shown: relative, the root by name.
fn place(relative: &str) -> String {
    if relative.is_empty() {
        "the project folder".to_string()
    } else {
        relative.to_string()
    }
}

/// A suggestion that also sets the working folder it belongs to.
fn within(value: &str, detail: &str, cwd: &str) -> Suggestion {
    Suggestion { value: value.into(), detail: detail.into(), fills: Some((CWD.into(), cwd.into())) }
}

/// The folders of `dirs` that hold `dir`, the outermost first.
fn holders<'a>(dirs: &'a [&'a str], dir: &str) -> Vec<&'a str> {
    let mut holding: Vec<&str> = dirs.iter().copied().filter(|other| dir == *other || dir.starts_with(&format!("{other}/"))).collect();
    holding.sort_by_key(|other| other.len());
    holding
}

/// The marker files of a project, by kind, and its root.
struct Markers<'a> {
    root: &'a str,
    cargo: Vec<&'a str>,
    go: Vec<&'a str>,
    cmake: Vec<&'a str>,
    make: Vec<&'a str>,
}

impl<'a> Markers<'a> {
    fn new(root: &'a str, markers: &[&'a str]) -> Self {
        let named = |name: &str| markers.iter().copied().filter(|marker| file_name_of(marker) == name).take(LIMIT).collect::<Vec<_>>();
        Self { root, cargo: named("Cargo.toml"), go: named("go.mod"), cmake: named("CMakeLists.txt"), make: named("Makefile") }
    }

    fn relative(&self, dir: &str) -> String {
        relative_to(dir, self.root).trim_matches('/').to_string()
    }

    /// The folders of `files` to offer as working folders.
    fn folders(&self, files: &[&str]) -> Vec<Suggestion> {
        unique(
            files.iter().map(|file| self.relative(folder(file))).map(|dir| Suggestion::new(&dir, &place(&dir))).filter(|dir| !dir.value.is_empty()).collect(),
        )
    }
}

impl Ide {
    /// Reads what the open project offers. Only project files are read
    /// (`Cargo.toml`, `Makefile`, `CMakeLists.txt`), a limited number.
    pub(crate) fn run_facts(&self) -> Facts {
        let Some(workspace) = &self.workspace else {
            return Facts::default();
        };
        let found = workspace.index.project_markers();
        let markers = Markers::new(&workspace.root, &found);
        let mut facts = Facts {
            rust_folders: markers.folders(&markers.cargo),
            go_folders: markers.folders(&markers.go),
            c_folders: markers.folders(&[&markers.cmake[..], &markers.make[..]].concat()),
            ..Default::default()
        };
        self.cargo_facts(&markers, &mut facts);
        self.go_facts(&markers, &mut facts);
        self.c_facts(&markers, &mut facts);
        facts
    }

    fn cargo_facts(&self, markers: &Markers, facts: &mut Facts) {
        let dirs: Vec<&str> = markers.cargo.iter().map(|file| folder(file)).collect();
        let index = self.workspace.as_ref().map(|workspace| &workspace.index);

        for file in &markers.cargo {
            let manifest = self.services.fs.read_to_string(file).map(|text| cargo_manifest(&text)).unwrap_or_default();
            let dir = folder(file);
            // Cargo is run from the outermost project: a workspace's root.
            let cwd = markers.relative(holders(&dirs, dir).first().copied().unwrap_or(dir));
            let detail = place(&markers.relative(dir));
            let name = manifest.name.clone().unwrap_or_default();
            let has_main = index.is_some_and(|index| index.contains(&format!("{dir}/src/main.rs")));
            facts.packages.extend(manifest.name.iter().map(|name| within(name, &detail, &cwd)));
            facts.bins.extend(manifest.name.iter().filter(|_| has_main).chain(&manifest.bins).map(|bin| within(bin, &detail, &cwd)));
            facts.features.extend(manifest.features.iter().map(|feature| Suggestion::new(feature, &format!("feature of {name}"))));
        }

        (facts.packages, facts.bins, facts.features) =
            (unique(facts.packages.split_off(0)), unique(facts.bins.split_off(0)), unique(facts.features.split_off(0)));
    }

    /// Go packages are named from their module: `./cmd/server`. Those
    /// with a `main.go` can be run, those with tests tested.
    fn go_facts(&self, markers: &Markers, facts: &mut Facts) {
        let Some(workspace) = self.workspace.as_ref().filter(|_| !markers.go.is_empty()) else {
            return;
        };
        let modules: Vec<&str> = markers.go.iter().map(|file| folder(file)).collect();
        let package = |file: &str| {
            let dir = folder(file);
            let module = holders(&modules, dir).last().copied()?;
            let inside = relative_to(dir, module).trim_matches('/');
            let value = if inside.is_empty() { ".".to_string() } else { format!("./{inside}") };
            let cwd = markers.relative(module);
            Some(within(&value, &format!("in {}", place(&cwd)), &cwd))
        };
        let all = modules.iter().map(|module| markers.relative(module)).map(|cwd| within("./...", &format!("every package in {}", place(&cwd)), &cwd));
        let go_files = || workspace.index.files().filter(|file| file.ends_with(".go"));
        facts.go_mains = unique(go_files().filter(|file| file_name_of(file) == "main.go").filter_map(package).collect());
        facts.go_packages = unique(all.chain(go_files().filter(|file| file.ends_with("_test.go")).filter_map(package)).collect());
    }

    fn c_facts(&self, markers: &Markers, facts: &mut Facts) {
        let read = |file: &str| self.services.fs.read_to_string(file).unwrap_or_default();
        let dirs: Vec<&str> = markers.cmake.iter().map(|file| folder(file)).collect();

        for file in &markers.make {
            let cwd = markers.relative(folder(file));
            facts.make_targets.extend(make_targets(&read(file)).iter().map(|target| within(target, &format!("in {}", place(&cwd)), &cwd)));
        }

        for file in &markers.cmake {
            // CMake builds from the outermost CMakeLists.txt.
            let top = holders(&dirs, folder(file)).first().copied().unwrap_or_default();
            let cwd = markers.relative(top);
            facts.cmake_targets.extend(cmake_targets(&read(file)).iter().map(|target| within(target, &format!("in {}", place(&cwd)), &cwd)));
            let built = ["build", "cmake-build-debug", "cmake-build-release", "out"].into_iter().filter(|name| self.is_folder(&format!("{top}/{name}")));
            facts.build_folders.extend(built.map(|name| within(name, &format!("in {}", place(&cwd)), &cwd)));
        }

        (facts.make_targets, facts.cmake_targets, facts.build_folders) =
            (unique(facts.make_targets.split_off(0)), unique(facts.cmake_targets.split_off(0)), unique(facts.build_folders.split_off(0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn values(suggestions: &[Suggestion]) -> Vec<(&str, &str)> {
        suggestions.iter().map(|suggestion| (suggestion.value.as_str(), suggestion.fills.as_ref().map_or("-", |(_, cwd)| cwd.as_str()))).collect()
    }

    fn ide(fs: MemoryFs) -> Ide {
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide
    }

    #[test]
    fn project_files_are_read_for_what_they_name() {
        let manifest =
            cargo_manifest("[package]\nname = \"api\"\n[[bin]]\nname = \"server\"\n[[bin]]\nname = \"worker\"\n[features]\ntls = []\ndefault = [\"tls\"]\n");
        assert_eq!(
            manifest,
            Manifest { name: Some("api".into()), bins: vec!["server".into(), "worker".into()], features: vec!["default".into(), "tls".into()] }
        );
        assert_eq!(cargo_manifest("[workspace]\nmembers = []\n"), Manifest::default());
        assert_eq!(cargo_manifest("not toml ["), Manifest::default());
        let makefile = ".PHONY: all clean\nCC := gcc\nOUT:=x\nall: app\n\t$(CC) main.c\napp: main.o\n%.o: %.c\nclean:\n\trm -f app\nall: again\n";
        assert_eq!(make_targets(makefile), ["all", "app", "clean"]);
        let cmake = "project(demo C)\nadd_executable(demo main.c)\n  add_library(stats STATIC stats.c)\nadd_executable(${NAME} x.c)\nadd_executable(\n";
        assert_eq!(cmake_targets(cmake), ["demo", "stats"]);
    }

    #[test]
    fn cargo_packages_programs_and_features_come_with_the_folder_cargo_runs_in() {
        let fs = MemoryFs::new()
            .with_file("/w/back/Cargo.toml", "[workspace]\nmembers = [\"api\", \"core\"]\n")
            .with_file("/w/back/api/Cargo.toml", "[package]\nname = \"api\"\n[features]\ntls = []\n")
            .with_file("/w/back/api/src/main.rs", "fn main() {}\n")
            .with_file("/w/back/core/Cargo.toml", "[package]\nname = \"core\"\n")
            .with_file("/w/back/core/src/lib.rs", "");
        let facts = ide(fs).run_facts();
        assert_eq!(values(&facts.packages), [("api", "back"), ("core", "back")]);
        assert_eq!(values(&facts.bins), [("api", "back")], "a library has no program to run");
        assert_eq!((facts.features[0].value.as_str(), facts.features[0].detail.as_str()), ("tls", "feature of api"));
        assert_eq!(facts.packages[0].detail, "back/api");
        assert_eq!(values(&facts.folders("Rust")), [("back", "-"), ("back/api", "-"), ("back/core", "-")]);
        assert!(facts.folders("Go").is_empty() && facts.folders("Any project").len() == 3);
    }

    #[test]
    fn go_packages_are_named_from_their_module() {
        let fs = MemoryFs::new()
            .with_file("/w/go.mod", "module w\n")
            .with_file("/w/main.go", "package main\n")
            .with_file("/w/cmd/server/main.go", "package main\n")
            .with_file("/w/internal/store/store_test.go", "package store\n")
            .with_file("/w/tools/go.mod", "module tools\n")
            .with_file("/w/tools/gen/main.go", "package main\n");
        let facts = ide(fs).run_facts();
        assert_eq!(values(&facts.go_mains), [(".", ""), ("./cmd/server", ""), ("./gen", "tools")]);
        assert_eq!(values(&facts.go_packages), [("./...", ""), ("./internal/store", ""), ("./...", "tools")]);
        assert_eq!(facts.go_mains[2].detail, "in tools");
        assert_eq!(values(&facts.folders("Go")), [("tools", "-")], "the project folder itself needs no entry");
    }

    #[test]
    fn make_and_cmake_targets_and_existing_build_folders_are_offered() {
        let fs = MemoryFs::new()
            .with_file("/w/c/CMakeLists.txt", "add_executable(app main.c)\nadd_subdirectory(lib)\n")
            .with_file("/w/c/lib/CMakeLists.txt", "add_library(stats stats.c)\n")
            .with_file("/w/c/cmake-build-debug/CMakeCache.txt", "")
            .with_file("/w/Makefile", "all: app\napp:\n\tcc main.c\n");
        let facts = ide(fs).run_facts();
        assert_eq!(values(&facts.cmake_targets), [("app", "c"), ("stats", "c")]);
        // Detecting the CMake targets has made `build` already.
        assert_eq!(values(&facts.build_folders), [("build", "c"), ("cmake-build-debug", "c")]);
        assert_eq!(values(&facts.make_targets), [("all", ""), ("app", "")]);
        assert_eq!(Ide::new(test_services(MemoryFs::new())).run_facts(), Facts::default());
    }
}
