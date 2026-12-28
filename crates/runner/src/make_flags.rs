//! How a Makefile compiles its files: `make` is asked what it would do,
//! without doing it, and its commands are read.

use crate::cmake_model::COMMANDS_FILE;
use crate::config::{Action, RunConfig, Toolchain};
use crate::custom::split_command;
use aide_process::CommandSpec;
use aide_workspace::{extension_of, normalize_path, FileSystem};
use serde_json::{json, Value};

/// Where the commands of the project are kept, relative to it.
pub const MAKE_FLAGS: &str = ".aide/flags";
const COMPILERS: [&str; 8] = ["cc", "gcc", "clang", "c++", "g++", "clang++", "cl", "clang-cl"];
const SOURCES: [&str; 6] = ["c", "cc", "cpp", "cxx", "c++", "m"];

/// Lists every command of the Makefile at `dir`; nothing is built.
pub fn dry_run(dir: &str) -> RunConfig {
    let make = CommandSpec::new("make").args(["--dry-run", "--always-make", "--keep-going", "--print-directory"]).cwd(dir);
    RunConfig::new("make --dry-run", Action::Build, Toolchain::Make).step(make)
}

/// `gcc`, `/usr/bin/clang++-18` or `arm-none-eabi-gcc`.
fn is_compiler(word: &str) -> bool {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.strip_suffix(".exe").unwrap_or(name).trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    COMPILERS.iter().any(|known| name == *known || name.strip_suffix(known).is_some_and(|before| before.ends_with('-')))
}

/// The commands of one line, which may have several: `cd a && cc -c b.c`.
fn commands_in(line: &str) -> impl Iterator<Item = Vec<String>> + '_ {
    line.split("&&").flat_map(|part| part.split(';')).map(split_command).filter(|words| !words.is_empty())
}

/// An entry for every source file that a command compiles.
fn entries_of(words: &[String], folder: &str) -> Vec<Value> {
    let Some(at) = words.iter().take(3).position(|word| is_compiler(word)) else {
        return Vec::new();
    };
    let words = &words[at..];
    let is_source = |word: &&String| !word.starts_with('-') && SOURCES.contains(&extension_of(word).as_str());
    words[1..].iter().filter(is_source).map(|file| json!({ "directory": folder, "file": file, "arguments": words })).collect()
}

fn entered(line: &str) -> Option<&str> {
    line.split_once("Entering directory ")?.1.trim().trim_matches(['\'', '`', '"']).into()
}

/// Reads what [`dry_run`] printed.
fn entries(dir: &str, output: &str) -> Vec<Value> {
    let output = output.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut folders = vec![dir.to_string()];
    let mut found = Vec::new();

    for line in output.lines() {
        if let Some(folder) = entered(line) {
            folders.push(normalize_path(folder));
            continue;
        }

        if line.contains("Leaving directory ") {
            folders.truncate(folders.len().saturating_sub(1).max(1));
            continue;
        }

        let mut folder = folders.last().cloned().unwrap_or_default();

        for words in commands_in(line) {
            match (words[0].as_str(), words.get(1)) {
                ("cd", Some(to)) => folder = normalize_path(&if to.starts_with('/') || to.contains(':') { to.clone() } else { format!("{folder}/{to}") }),
                _ => found.extend(entries_of(&words, &folder)),
            }
        }
    }

    found
}

/// Writes the compiler's commands found in `output`; returns how many
/// files they are for.
pub fn write_make_commands(dir: &str, output: &str, fs: &dyn FileSystem) -> usize {
    let found = entries(dir, output);
    let folder = format!("{dir}/{MAKE_FLAGS}");

    if found.is_empty() || fs.create_dir_all(&folder).is_err() {
        return 0;
    }

    let text = serde_json::to_string_pretty(&found).unwrap_or_default();
    fs.write(&format!("{folder}/{COMMANDS_FILE}"), text.as_bytes()).map_or(0, |()| found.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_workspace::MemoryFs;

    #[test]
    fn compilers_are_known_by_their_names() {
        let known = ["gcc", "/usr/bin/clang++-18", "arm-none-eabi-gcc", "C:/llvm/clang.exe", "g++-13.2"];
        assert!(known.into_iter().all(is_compiler));
        assert!(!["ar", "echo", "my-ccache", "ld", "cclean"].into_iter().any(is_compiler));
    }

    #[test]
    fn every_compiled_file_gets_its_command_and_folder() {
        let output = "make: Entering directory '/w'\ncc -DX=1 -Iinc \\\n  -c -o a.o src/a.c\nmake[1]: Entering directory '/w/lib'\n\
                      ccache gcc -c b.c c.c\nmake[1]: Leaving directory '/w/lib'\ncd sub && g++ -c d.cpp; echo done e.c\ncc -o app a.o b.o\n";
        let found: Vec<(String, String)> =
            entries("/w", output).iter().map(|one| (one["directory"].as_str().unwrap().to_string(), one["file"].as_str().unwrap().to_string())).collect();
        let expected = [("/w", "src/a.c"), ("/w/lib", "b.c"), ("/w/lib", "c.c"), ("/w/sub", "d.cpp")];
        assert_eq!(found, expected.map(|(folder, file)| (folder.to_string(), file.to_string())));
        assert_eq!(entries("/w", output)[0]["arguments"], json!(["cc", "-DX=1", "-Iinc", "-c", "-o", "a.o", "src/a.c"]));
        assert_eq!(entries("/w", output)[1]["arguments"][0], json!("gcc"));
    }

    #[test]
    fn nothing_is_written_when_nothing_is_compiled() {
        let fs = MemoryFs::new();
        assert_eq!(write_make_commands("/w", "echo hello\n", &fs), 0);
        assert_eq!(write_make_commands("/w", "cc -c a.c\n", &fs), 1);
        assert!(fs.is_file("/w/.aide/flags/compile_commands.json"));
    }
}
