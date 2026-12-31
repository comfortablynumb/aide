//! Linters that look at a file, or at the project it is in, whenever it
//! is saved: which one a file has, and how its messages are read.

use crate::custom::split_command;
use crate::problems::{split_location, Problem, ProblemParser, Severity};
use aide_process::CommandSpec;

/// Stands for the saved file in a command.
const FILE: &str = "{file}";

/// Where a linter is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Home {
    /// The project folder.
    Project,
    /// The Cargo workspace or package of the file: rustc writes paths
    /// from there.
    Cargo,
    /// The folder of the file.
    Folder,
}

struct Linter {
    extensions: &'static [&'static str],
    program: &'static str,
    args: &'static [&'static str],
    home: Home,
}

const fn linter(extensions: &'static [&'static str], program: &'static str, args: &'static [&'static str], home: Home) -> Linter {
    Linter { extensions, program, args, home }
}

/// What is run without a command of the user, when it is installed.
const LINTERS: [Linter; 8] = [
    linter(&["rs"], "cargo", &["clippy", "--quiet"], Home::Cargo),
    linter(&["go"], "go", &["vet", "."], Home::Folder),
    linter(&["py", "pyi"], "ruff", &["check", "--output-format", "concise", FILE], Home::Project),
    linter(&["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"], "eslint", &[FILE], Home::Project),
    linter(&["sh", "bash"], "shellcheck", &["-f", "gcc", FILE], Home::Project),
    linter(&["rb"], "rubocop", &["--format", "emacs", FILE], Home::Project),
    linter(&["lua"], "luacheck", &["--formatter", "plain", FILE], Home::Project),
    linter(&["yaml", "yml"], "yamllint", &["-f", "parsable", FILE], Home::Project),
];

/// What is asked about the computer to find a linter.
pub struct Surroundings<'a> {
    /// The open folder.
    pub root: &'a str,
    /// Full path of an installed program.
    pub find_program: &'a dyn Fn(&str) -> Option<String>,
    pub read: &'a dyn Fn(&str) -> Option<String>,
}

/// A linter ready to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Name of the linter, as the source of its problems.
    pub name: String,
    pub command: CommandSpec,
    /// What its results replace: those of the same key.
    pub key: String,
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(folder, _)| folder).filter(|folder| !folder.is_empty())
}

/// The folders around a file, the nearest first, up to `root`.
fn folders<'a>(file: &'a str, root: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::successors(parent(file), |folder| parent(folder)).take_while(move |folder| folder.len() >= root.len() && folder.starts_with(root))
}

/// The workspace around a file, or its package.
fn cargo_home(file: &str, around: &Surroundings) -> Option<String> {
    let manifests: Vec<(&str, String)> =
        folders(file, around.root).filter_map(|folder| Some((folder, (around.read)(&format!("{folder}/Cargo.toml"))?))).collect();
    let workspace = manifests.iter().find(|(_, text)| text.lines().any(|line| line.trim() == "[workspace]"));
    workspace.or(manifests.first()).map(|(folder, _)| folder.to_string())
}

/// ESLint belongs to a project; one installed for the whole computer
/// comes second.
fn local_program(name: &str, file: &str, around: &Surroundings) -> Option<String> {
    let names = if cfg!(windows) { [format!("{name}.cmd"), name.to_string()] } else { [name.to_string(), format!("{name}.cmd")] };
    let candidates = folders(file, around.root).flat_map(|folder| names.iter().map(move |name| format!("{folder}/node_modules/.bin/{name}")));
    candidates.into_iter().find(|path| (around.read)(path).is_some()).or_else(|| (around.find_program)(name))
}

fn to_check(name: &str, words: Vec<String>, (cwd, file): (&str, &str), program: String) -> Check {
    let per_file = words.iter().any(|word| word.contains(FILE));
    let args = words.iter().map(|word| word.replace(FILE, file));
    let key = format!("{name} {}", if per_file { file } else { cwd });
    Check { name: name.to_string(), command: CommandSpec::new(program).args(args).cwd(cwd), key }
}

/// The check of `file`: the user's `command` for files of its kind, else
/// the known linter. `None` when there is none or it is not installed.
pub fn check_for(file: &str, command: Option<&str>, around: &Surroundings) -> Option<Check> {
    if let Some(command) = command {
        let mut words = split_command(command).into_iter();
        let program = words.next()?;
        let name = program.rsplit(['/', '\\']).next().unwrap_or(&program).to_string();
        let found = (around.find_program)(&program).unwrap_or(program);
        return Some(to_check(&name, words.collect(), (around.root, file), found));
    }

    let extension = file.rsplit_once('.').map(|(_, extension)| extension.to_lowercase())?;
    let linter = LINTERS.iter().find(|linter| linter.extensions.contains(&extension.as_str()))?;
    let cwd = match linter.home {
        Home::Project => around.root.to_string(),
        Home::Cargo => cargo_home(file, around)?,
        Home::Folder => parent(file)?.to_string(),
    };
    let clippy = linter.home == Home::Cargo;

    if clippy {
        (around.find_program)("cargo-clippy")?;
    }

    let program = local_program(linter.program, file, around)?;
    let words = linter.args.iter().map(|word| word.to_string()).collect();
    Some(to_check(if clippy { "clippy" } else { linter.program }, words, (&cwd, file), program))
}

/// How bad a message is, by the word or letter it starts with, and the
/// message without it.
fn severity_of(message: &str) -> (Severity, &str) {
    const WORDS: [(&str, Severity); 10] = [
        ("error: ", Severity::Error),
        ("[error] ", Severity::Error),
        ("E: ", Severity::Error),
        ("F: ", Severity::Error),
        ("warning: ", Severity::Warning),
        ("[warning] ", Severity::Warning),
        ("W: ", Severity::Warning),
        ("C: ", Severity::Warning),
        ("note: ", Severity::Info),
        ("info: ", Severity::Info),
    ];
    let found = WORDS.iter().find_map(|(word, severity)| Some((*severity, message.strip_prefix(word)?)));
    found.unwrap_or((Severity::Warning, message))
}

/// `path:line:column: message`, or without the column.
fn located(line: &str) -> Option<Problem> {
    let (place, message) = line.split_once(": ")?;
    let (path, line, column) = split_location(place)?;
    let (severity, message) = severity_of(message.trim());
    Some(Problem { severity, message: message.to_string(), path, line, column, source: String::new() })
}

/// `  3:5  error  message  rule`, below the name of the file.
fn below(file: &str, line: &str) -> Option<Problem> {
    let mut parts = line.trim().splitn(2, "  ");
    let (row, column) = parts.next()?.split_once(':')?;
    let (row, column) = (row.parse().ok()?, column.parse().ok()?);
    let (level, message) = parts.next()?.trim().split_once("  ")?;
    let severity = match level.trim() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        _ => return None,
    };
    let message = message.split("  ").map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    Some(Problem { severity, message, path: file.to_string(), line: row, column, source: String::new() })
}

/// The problems a linter wrote.
pub fn check_problems(output: &str, source: &str) -> Vec<Problem> {
    let mut parser = ProblemParser::default();
    let mut file = "";
    let mut found = Vec::new();

    for line in output.lines() {
        let problem = parser.feed(line).or_else(|| located(line)).or_else(|| below(file, line));

        if problem.is_none() && !line.trim().is_empty() && !line.starts_with(' ') {
            file = line.trim();
        }

        found.extend(problem.map(|problem| Problem { source: source.to_string(), ..problem }));
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(file: &str, command: Option<&str>, files: &[(&str, &str)]) -> Option<Check> {
        let installed = ["cargo", "cargo-clippy", "go", "ruff", "mypy"];
        let read = |path: &str| files.iter().find(|(name, _)| *name == path).map(|(_, text)| text.to_string());
        let find_program = |name: &str| installed.contains(&name).then(|| name.to_string());
        check_for(file, command, &Surroundings { root: "/w", find_program: &find_program, read: &read })
    }

    fn shown(check: Option<Check>) -> (String, String) {
        let check = check.unwrap();
        (check.command.display(), check.command.cwd.unwrap())
    }

    #[test]
    fn every_kind_of_file_has_its_linter() {
        assert_eq!(shown(check("/w/a/b.py", None, &[])), ("ruff check --output-format concise /w/a/b.py".into(), "/w".into()));
        assert_eq!(shown(check("/w/a/b.go", None, &[])), ("go vet .".into(), "/w/a".into()));
        let cargo = [("/w/Cargo.toml", "[workspace]\n"), ("/w/x/Cargo.toml", "[package]\n")];
        assert_eq!(shown(check("/w/x/src/lib.rs", None, &cargo)), ("cargo clippy --quiet".into(), "/w".into()));
        assert_eq!(shown(check("/w/x/src/lib.rs", None, &cargo[1..])).1, "/w/x");
        assert_eq!(check("/w/x/src/lib.rs", None, &[]), None, "no package");
        assert_eq!(check("/w/a.sh", None, &[]), None, "not installed");
        assert_eq!(check("/w/a.txt", None, &[]), None);
        let bin = if cfg!(windows) { "/w/node_modules/.bin/eslint.cmd" } else { "/w/node_modules/.bin/eslint" };
        assert_eq!(shown(check("/w/src/a.ts", None, &[(bin, "")])).0, format!("{bin} /w/src/a.ts"));
    }

    #[test]
    fn a_command_of_the_user_comes_first() {
        let mypy = check("/w/a b.py", Some("mypy --strict {file}"), &[]).unwrap();
        assert_eq!((mypy.name.as_str(), mypy.command.args.as_slice()), ("mypy", &["--strict".to_string(), "/w/a b.py".to_string()][..]));
        assert_eq!(mypy.key, "mypy /w/a b.py");
        assert_eq!(check("/w/a.py", Some("mypy ."), &[]).unwrap().key, "mypy /w", "one result for the project");
        assert_eq!(check("/w/a.py", Some(""), &[]), None, "an empty one turns the check off");
    }

    #[test]
    fn reads_what_linters_write() {
        let one = |line: &str| {
            let problem = check_problems(line, "x").pop().unwrap();
            (problem.path, problem.line, problem.column, problem.severity, problem.message)
        };
        assert_eq!(one("a.py:1:8: F401 [*] `os` imported but unused"), ("a.py".into(), 1, 8, Severity::Warning, "F401 [*] `os` imported but unused".into()));
        assert_eq!(one("a.sh:3:1: note: Double quote [SC2086]").3, Severity::Info);
        assert_eq!(one("a.yml:2:1: [error] too many spaces (indentation)").4, "too many spaces (indentation)");
        assert_eq!(one("a.py:4: error: Incompatible types").2, 1);
        assert_eq!(one("C:\\w\\a.rb:4:2: C: Style/X: Use y"), ("C:\\w\\a.rb".into(), 4, 2, Severity::Warning, "Style/X: Use y".into()));
        assert_eq!(one("a.ts(3,5): error TS2322: Type").1, 3);
    }

    #[test]
    fn reads_messages_listed_below_their_file() {
        let output = "\n/w/a.js\n  1:5   error    'x' is never used  no-unused-vars\n  3:10  warning  Unexpected console statement  no-console\n\n/w/b.js\n  2:1  error  Parsing error: no\n\n\u{2716} 3 problems (2 errors, 1 warning)\n";
        let found = check_problems(output, "eslint");
        let rows: Vec<(&str, usize, usize, &str)> =
            found.iter().map(|problem| (problem.path.as_str(), problem.line, problem.column, problem.message.as_str())).collect();
        assert_eq!(rows[0], ("/w/a.js", 1, 5, "'x' is never used no-unused-vars"));
        assert_eq!((rows.len(), rows[1].1, found[1].severity, rows[2].0), (3, 3, Severity::Warning, "/w/b.js"));
        assert!(check_problems("All checks passed!\nFound 0 errors.\nChecking a: 3 files", "ruff").is_empty());
    }
}
