//! Go programs, measured by the profiler in Go's own library. A program
//! has to switch it on itself; an overlay of the build adds that to the
//! package without touching its files.

use crate::model::{Function, Profile, Recorder};
use aide_process::{CommandSpec, ProcessHost};
use aide_workspace::FileSystem;
use serde_json::{json, Map, Value};

/// The file the overlay adds, and what `main` is called in it.
const STARTER: &str = "aide_profile_main.go";
const RENAMED: &str = "aideProfiledMain";
const START: &str = include_str!("starter.go.txt");
/// Where the program writes its profiles.
pub(crate) const FOLDER_VARIABLE: &str = "AIDE_PROFILE";
const MAIN: &str = "func main()";

/// Whether a file of the package takes part in the build as far as its
/// first lines tell.
fn is_left_out(text: &str) -> bool {
    let head = text.lines().take_while(|line| !line.starts_with("package "));
    head.into_iter().any(|line| line.starts_with("//go:build ignore") || line.starts_with("// +build ignore"))
}

/// The text with its `main` under another name, in the same lines.
fn renamed(text: &str) -> Option<String> {
    let at = if text.starts_with(MAIN) { 0 } else { text.find(&format!("\n{MAIN}"))? + 1 };
    Some(format!("{}func {RENAMED}(){}", &text[..at], &text[at + MAIN.len()..]))
}

/// Writes the overlay for the package or file `source` into `folder`;
/// returns the path to give to `go build -overlay`.
pub(crate) fn write_overlay(fs: &dyn FileSystem, source: &str, folder: &str) -> Result<String, String> {
    let (package, files) = match source.strip_suffix(".go").and_then(|_| aide_workspace::parent_of(source)) {
        Some(package) => (package, vec![aide_workspace::file_name_of(source).to_string()]),
        None => (source, fs.read_dir(source).map_err(|error| error.to_string())?),
    };
    let alone = source.ends_with(".go");
    let mut replaced = Map::new();

    for name in files.iter().filter(|name| name.ends_with(".go") && !name.ends_with("_test.go")) {
        let text = fs.read_to_string(&format!("{package}/{name}")).unwrap_or_default();
        let Some(changed) = renamed(&text).filter(|_| !is_left_out(&text)) else {
            continue;
        };
        // A build of one file takes no other file in.
        let changed = if alone { joined(&changed) } else { changed };
        let stored = format!("{folder}/{name}");
        fs.write(&stored, changed.as_bytes()).map_err(|error| error.to_string())?;
        replaced.insert(format!("{package}/{name}"), Value::String(stored));
    }

    if replaced.is_empty() {
        return Err(format!("no {MAIN} was found in {source}"));
    }

    if !alone {
        let stored = format!("{folder}/{STARTER}");
        fs.write(&stored, START.as_bytes()).map_err(|error| error.to_string())?;
        replaced.insert(format!("{package}/{STARTER}"), Value::String(stored));
    }

    let overlay = format!("{folder}/overlay.json");
    fs.write(&overlay, json!({ "Replace": replaced }).to_string().as_bytes()).map_err(|error| error.to_string())?;
    Ok(overlay)
}

/// The starter put into the text of the only file: its imports go behind
/// the package clause, on the same line, and the rest to the end.
fn joined(text: &str) -> String {
    let (imports, functions) = START.split_once("func main()").unwrap_or((START, ""));
    let names = imports.lines().filter(|line| line.contains('"')).map(|line| {
        let path = line.trim();
        // Under names of its own, as the file may import them too.
        format!("aide{} {path}", path.trim_matches('"').rsplit('/').next().unwrap_or_default())
    });
    let names = names.collect::<Vec<_>>().join("; ");
    let mut functions = format!("func main(){functions}");

    for package in ["fmt", "os", "pprof", "sync", "time"] {
        functions = functions.replace(&format!("{package}."), &format!("aide{package}."));
    }

    let clause = |line: &str| {
        if line.starts_with("package ") {
            format!("{}; import ({names})", line.split("//").next().unwrap_or(line).trim_end())
        } else {
            line.to_string()
        }
    };
    let text = text.lines().map(clause).collect::<Vec<_>>().join("\n");
    format!("{text}\n\n{functions}")
}

/// Reads the profiles the program left in `folder`.
pub(crate) fn collect(host: &dyn ProcessHost, fs: &dyn FileSystem, folder: &str) -> Result<Profile, String> {
    let names = fs.read_dir(folder).map_err(|error| error.to_string())?;
    // One that was being written when the program was ended is empty.
    let whole = |name: &str| fs.stat(&format!("{folder}/{name}")).is_ok_and(|stat| stat.len > 0);
    // Without the folder: a long run leaves many of them.
    let files: Vec<String> = names.into_iter().filter(|name| name.ends_with(".pprof") && whole(name)).collect();

    if files.is_empty() {
        return Err("the program left no profile: it ended through os.Exit, or was stopped, within its first second".to_string());
    }

    let spec = CommandSpec::new("go").args(["tool", "pprof", "-raw"]).args(files).cwd(folder);
    let output = host.capture(&spec).map_err(|error| error.to_string())?;

    if !output.success() {
        return Err(format!("go tool pprof failed: {}", output.stderr.lines().next_back().unwrap_or("no reason given")));
    }

    parse_pprof(&output.stdout)
}

/// `main.work C:/w/main.go:20:0 s=19` as a function.
fn function(text: &str) -> Option<Function> {
    let (text, start) = text.trim().rsplit_once(" s=").unwrap_or((text.trim(), "0"));
    // The path may have spaces, a name with type parameters too.
    let name_end = text.match_indices(' ').map(|(at, _)| at).find(|at| {
        let rest = &text[at + 1..];
        rest.starts_with('/') || rest.get(1..3).is_some_and(|drive| drive == ":/" || drive == ":\\") || rest.starts_with("_cgo") || rest.starts_with("<")
    });
    let Some(name_end) = name_end else {
        return (!text.is_empty()).then(|| Function::new(text));
    };
    let (name, place) = (&text[..name_end], &text[name_end + 1..]);
    let numbers = |text: &str| text.rsplit_once(':').filter(|(_, number)| number.parse::<usize>().is_ok()).map(|(path, _)| path.len());
    let path = numbers(place).map_or(place, |end| &place[..end]);
    let path = numbers(path).map_or(path, |end| &path[..end]);
    let name = if name.ends_with(RENAMED) { "main.main" } else { name };
    Some(Function::new(name).at(path, start.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)))
}

/// The functions at one address, an inlined one before the one it was
/// put into.
type Places = std::collections::HashMap<u64, Vec<Function>>;

fn places(text: &str) -> Places {
    let mut places = Places::new();
    let mut last = 0;

    for line in text.lines().skip_while(|line| *line != "Locations").skip(1).take_while(|line| *line != "Mappings") {
        let start = line.split_once(": 0x").and_then(|(id, rest)| Some((id.trim().parse().ok()?, rest.split_once(' ')?.1)));
        let (id, rest) = start.unwrap_or((last, line));
        last = id;
        // `M=1`, and `[F]` for folded functions.
        let rest = rest.trim_start();
        let rest = if rest.starts_with("M=") { rest.split_once(' ').map_or("", |(_, rest)| rest) } else { rest };
        let rest = rest.trim_start().trim_start_matches("[F] ");
        // The starter itself is not part of the program.
        let found = function(rest).filter(|found| !found.file.as_deref().is_some_and(|file| file.ends_with(STARTER)));
        places.entry(id).or_default().extend(found);
    }

    places
}

/// Reads the output of `go tool pprof -raw`.
pub fn parse_pprof(text: &str) -> Result<Profile, String> {
    let places = places(text);
    let mut recorder = Recorder::new("All");
    let samples = text.lines().skip_while(|line| *line != "Samples:").skip(2).take_while(|line| *line != "Locations");

    for line in samples {
        // Labels stand on lines of their own.
        let Some((values, addresses)) = line.split_once(": ") else {
            continue;
        };
        let Some(nanos) = values.split_whitespace().next_back().and_then(|value| value.parse::<u64>().ok()) else {
            continue;
        };
        let inner_first = addresses.split_whitespace().filter_map(|id| places.get(&id.parse().ok()?)).flatten();
        let stack: Vec<&Function> = inner_first.collect();
        recorder.add(stack.into_iter().rev(), nanos / 1000);
    }

    recorder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_workspace::MemoryFs;

    const RAW: &str = "PeriodType: cpu nanoseconds\nPeriod: 10000000\nSamples:\nsamples/count cpu/nanoseconds\n          2   20000000: 1 2 3 4 \n                bytes:[1]\n          1   10000000: 2 3 4 \nLocations\n     1: 0x7ff7 M=1 main.small C:/my work/main.go:6:0 s=5\n             main.mix[go.shape.int] C:/my work/main.go:13:0 s=9\n     2: 0x7ff8 M=1 main.aideProfiledMain C:/my work/main.go:28:0 s=27\n     3: 0x7ff9 M=1 main.main C:/my work/aide_profile_main.go:13:0 s=11\n     4: 0x7ffa M=1 runtime.main /usr/go/proc.go:285 s=148\nMappings\n1: 0x7ff7/0x7ff8/0x0 x\n";

    #[test]
    fn the_raw_text_of_pprof_becomes_a_tree() {
        let profile = parse_pprof(RAW).unwrap();
        assert_eq!(profile.total(), 30_000);
        let names: Vec<&str> = profile.path(4).into_iter().map(|node| profile.function(node).name.as_str()).collect();
        assert_eq!(names, ["All", "runtime.main", "main.main", "main.mix[go.shape.int]", "main.small"]);
        let small = profile.function(4);
        assert_eq!((small.file.as_deref(), small.line), (Some("C:/my work/main.go"), Some(5)));
        assert_eq!(profile.functions[1].file.as_deref(), Some("/usr/go/proc.go"));
    }

    #[test]
    fn the_overlay_renames_main_and_leaves_the_package_alone() {
        let main = "package main\n\nfunc main() {\n\twork()\n}\n";
        let fs = MemoryFs::new().with_file("/w/main.go", main).with_file("/w/work.go", "package main\n\nfunc work() {}\n");
        let fs = fs.with_file("/w/gen.go", "//go:build ignore\n\npackage main\n\nfunc main() {}\n").with_file("/w/p/x", "");
        let overlay: Value = serde_json::from_str(&fs.read_to_string(&write_overlay(&fs, "/w", "/w/p").unwrap()).unwrap()).unwrap();
        assert_eq!(overlay["Replace"], json!({ "/w/main.go": "/w/p/main.go", "/w/aide_profile_main.go": "/w/p/aide_profile_main.go" }));
        assert_eq!(fs.read_to_string("/w/p/main.go").unwrap(), main.replace("main()", "aideProfiledMain()"));
        assert_eq!(fs.read_to_string("/w/main.go").unwrap(), main);
        write_overlay(&fs, "/w/main.go", "/w/p").unwrap();
        let alone = fs.read_to_string("/w/p/main.go").unwrap();
        assert!(alone.starts_with("package main; import (aidefmt \"fmt\"; ") && alone.contains("aidepprof.StartCPUProfile") && alone.contains("func main() {"));
        assert_eq!(alone.lines().nth(2), Some("func aideProfiledMain() {"), "lines keep their numbers");
        assert!(write_overlay(&fs, "/w/work.go", "/w/p").is_err());
    }
}
