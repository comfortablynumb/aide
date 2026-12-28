//! What CMake tells about a build tree through its File API: the programs
//! it makes, and how every source file is compiled.

use crate::custom::split_command;
use aide_workspace::FileSystem;
use serde_json::{json, Value};

const REPLY: &str = ".cmake/api/v1/reply";
const QUERIES: [&str; 2] = ["codemodel-v2", "toolchains-v1"];

/// The list of the compiler's command for every file.
pub const COMMANDS_FILE: &str = "compile_commands.json";

/// A target that makes a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Executable {
    pub name: String,
    pub program: String,
    pub sources: Vec<String>,
}

/// A build tree at `folder` of the project at `dir`.
pub(crate) struct Tree<'a> {
    pub dir: &'a str,
    pub folder: String,
    /// Which of the build types a tree for several of them is asked for.
    pub build_type: Option<String>,
    pub fs: &'a dyn FileSystem,
}

impl Tree<'_> {
    /// Asks CMake to write its reply on the next configure run.
    pub fn request(&self) {
        let queries = format!("{}/.cmake/api/v1/query", self.folder);

        if self.fs.create_dir_all(&queries).is_ok() {
            for query in QUERIES {
                let _ = self.fs.write(&format!("{queries}/{query}"), b"");
            }
        }
    }

    /// A setting of the build tree.
    pub fn cached(&self, name: &str) -> Option<String> {
        let cache = self.fs.read_to_string(&format!("{}/CMakeCache.txt", self.folder)).ok()?;
        let value = |line: &str| Some(line.strip_prefix(name)?.strip_prefix(':')?.split_once('=')?.1.trim().to_string());
        cache.lines().find_map(value).filter(|value| !value.is_empty())
    }

    fn reply(&self, name: &str) -> Option<Value> {
        let text = self.fs.read_to_string(&format!("{}/{REPLY}/{name}", self.folder)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn replies(&self, prefix: &str) -> Vec<Value> {
        let names = self.fs.read_dir(&format!("{}/{REPLY}", self.folder)).unwrap_or_default();
        names.iter().filter(|name| name.starts_with(prefix) && name.ends_with(".json")).filter_map(|name| self.reply(name)).collect()
    }

    /// The targets of the build type; of the first one when the tree does
    /// not know it by that name.
    fn targets(&self) -> Vec<Value> {
        let model = self.replies("codemodel-v2-").pop().unwrap_or_default();
        let types: Vec<&Value> = model["configurations"].as_array().into_iter().flatten().collect();
        let chosen = types.iter().find(|one| one["name"].as_str() == self.build_type.as_deref()).or(types.first());
        let files = chosen.and_then(|one| one["targets"].as_array()).into_iter().flatten().filter_map(|target| target["jsonFile"].as_str());
        files.filter_map(|name| self.reply(name)).collect()
    }

    pub fn executables(&self) -> Vec<Executable> {
        let mut found: Vec<Executable> = self.targets().iter().filter_map(|target| self.executable(target)).collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found.dedup_by(|a, b| a.name == b.name);
        found
    }

    fn executable(&self, target: &Value) -> Option<Executable> {
        if target["type"].as_str()? != "EXECUTABLE" {
            return None;
        }

        let program = absolute(&self.folder, target["artifacts"].as_array()?.first()?["path"].as_str()?);
        let sources = sources_of(target).map(|path| absolute(self.dir, path)).collect();
        Some(Executable { name: target["name"].as_str()?.to_string(), program, sources })
    }

    /// Writes the compiler's commands where CMake does not do so itself:
    /// for Visual Studio and Xcode.
    pub fn write_commands(&self) {
        let generator = self.cached("CMAKE_GENERATOR").unwrap_or_default();

        if !["Visual Studio", "Xcode"].iter().any(|name| generator.starts_with(name)) {
            return;
        }

        let compilers = self.compilers();
        let entries: Vec<Value> = self.targets().iter().flat_map(|target| self.commands_of(target, &compilers)).collect();
        let path = format!("{}/{COMMANDS_FILE}", self.folder);
        let text = serde_json::to_string_pretty(&entries).unwrap_or_default();

        // clangd reads everything again when the file is written.
        if !entries.is_empty() && self.fs.read_to_string(&path).ok().as_deref() != Some(&text) {
            let _ = self.fs.write(&path, text.as_bytes());
        }
    }

    /// Languages and the paths of their compilers.
    fn compilers(&self) -> Vec<(String, String)> {
        let reply = self.replies("toolchains-v1-").pop().unwrap_or_default();
        let known = |one: &Value| Some((one["language"].as_str()?.to_string(), one["compiler"]["path"].as_str()?.to_string()));
        reply["toolchains"].as_array().into_iter().flatten().filter_map(known).collect()
    }

    fn commands_of(&self, target: &Value, compilers: &[(String, String)]) -> Vec<Value> {
        let sources: Vec<&str> = sources_of(target).collect();
        let mut entries = Vec::new();

        for group in target["compileGroups"].as_array().into_iter().flatten() {
            let Some((_, compiler)) = compilers.iter().find(|(language, _)| group["language"].as_str() == Some(language)) else {
                continue;
            };
            let arguments = arguments_of(group, compiler);
            let indexes = group["sourceIndexes"].as_array().into_iter().flatten().filter_map(Value::as_u64);

            for source in indexes.filter_map(|index| sources.get(index as usize)) {
                let file = absolute(self.dir, source);
                let arguments: Vec<&str> = arguments.iter().map(String::as_str).chain(["-c", &file]).collect();
                entries.push(json!({ "directory": self.folder, "file": file, "arguments": arguments }));
            }
        }

        entries
    }
}

fn sources_of(target: &Value) -> impl Iterator<Item = &str> {
    target["sources"].as_array().into_iter().flatten().map(|source| source["path"].as_str().unwrap_or_default())
}

/// The compiler and the options it gets for the files of a group.
fn arguments_of(group: &Value, compiler: &str) -> Vec<String> {
    let items = |key: &str, part: &str| group[key].as_array().into_iter().flatten().filter_map(|one| Some(one[part].as_str()?.to_string())).collect::<Vec<_>>();
    // Precompiled headers are of no use to another compiler, and it does
    // not take the checks together with all that Microsoft's does.
    let of_use = |option: &String| !["/Yu", "/Yc", "/Fp", "-Yu", "-Yc", "-Fp", "-fsanitize=", "/fsanitize="].iter().any(|prefix| option.starts_with(prefix));
    let mut arguments = vec![compiler.to_string()];
    arguments.extend(items("compileCommandFragments", "fragment").iter().flat_map(|fragment| split_command(fragment)).filter(of_use));
    arguments.extend(items("defines", "define").into_iter().map(|define| format!("-D{define}")));
    arguments.extend(items("includes", "path").into_iter().map(|path| format!("-I{path}")));
    arguments
}

fn absolute(base: &str, path: &str) -> String {
    let path = path.replace('\\', "/");

    if path.starts_with('/') || path.chars().nth(1) == Some(':') {
        return path;
    }

    format!("{base}/{path}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use aide_workspace::MemoryFs;

    /// The reply of CMake for a program `calc` with a Debug and a Release
    /// build, in the tree at `folder`.
    pub(crate) fn with_reply(fs: MemoryFs, folder: &str) -> MemoryFs {
        let at = |name: &str| format!("{folder}/{REPLY}/{name}");
        let model = r#"{"configurations":[
            {"name":"Debug","targets":[{"jsonFile":"target-calc-Debug-1.json"},{"jsonFile":"target-core-Debug-2.json"}]},
            {"name":"Release","targets":[{"jsonFile":"target-calc-Release-3.json"}]}]}"#;
        let calc = |kind: &str| {
            format!(
                r#"{{"name":"calc","type":"EXECUTABLE","artifacts":[{{"path":"{kind}/calc.exe"}}],"sources":[{{"path":"src/calc.c"}},{{"path":"src/more.c"}}],
                "compileGroups":[{{"language":"C","sourceIndexes":[1],"compileCommandFragments":[{{"fragment":"/Zi /Yuall.h -fsanitize=address -MDd"}}],
                "defines":[{{"define":"NAME=\"a b\""}}],"includes":[{{"path":"/p/inc"}}]}}]}}"#
            )
        };
        let library = r#"{"name":"core","type":"STATIC_LIBRARY","artifacts":[{"path":"core.lib"}]}"#;
        fs.with_file(&at("codemodel-v2-9.json"), model)
            .with_file(&at("target-calc-Debug-1.json"), &calc("Debug"))
            .with_file(&at("target-calc-Release-3.json"), &calc("Release"))
            .with_file(&at("target-core-Debug-2.json"), library)
            .with_file(&at("toolchains-v1-7.json"), r#"{"toolchains":[{"language":"C","compiler":{"path":"C:/vc/cl.exe"}}]}"#)
    }

    fn tree<'a>(fs: &'a dyn FileSystem, build_type: Option<&str>) -> Tree<'a> {
        Tree { dir: "/p", folder: "/p/b".into(), build_type: build_type.map(str::to_string), fs }
    }

    #[test]
    fn the_programs_are_those_of_the_build_type() {
        let fs = with_reply(MemoryFs::new(), "/p/b");
        let program = |build_type| tree(&fs, build_type).executables().remove(0).program;
        assert_eq!((program(Some("Release")), program(None)), ("/p/b/Release/calc.exe".to_string(), "/p/b/Debug/calc.exe".to_string()));
        assert_eq!(tree(&fs, Some("Debug")).executables()[0].sources, ["/p/src/calc.c", "/p/src/more.c"]);
    }

    #[test]
    fn the_commands_are_written_for_visual_studio_only() {
        let fs = with_reply(MemoryFs::new(), "/p/b").with_file("/p/b/CMakeCache.txt", "CMAKE_GENERATOR:INTERNAL=Ninja\n");
        tree(&fs, None).write_commands();
        assert!(!fs.exists("/p/b/compile_commands.json"), "Ninja's are written by CMake");
        let fs = fs.with_file("/p/b/CMakeCache.txt", "CMAKE_GENERATOR:INTERNAL=Visual Studio 17 2022\n");
        tree(&fs, None).write_commands();
        let written: Value = serde_json::from_str(&fs.read_to_string("/p/b/compile_commands.json").unwrap()).unwrap();
        let expected = json!(["C:/vc/cl.exe", "/Zi", "-MDd", "-DNAME=\"a b\"", "-I/p/inc", "-c", "/p/src/more.c"]);
        assert_eq!((&written[0]["file"], &written[0]["arguments"]), (&json!("/p/src/more.c"), &expected));
    }
}
