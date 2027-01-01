//! Running one file of a language that needs no project: which program
//! runs it, by its extension or by the line that starts with `#!`.

use crate::config::{Action, RunConfig, Toolchain};
use crate::custom::split_command;
use crate::local::{own_program, parent, Surroundings, Venv};
use aide_process::CommandSpec;
use aide_workspace::{extension_of, file_name_of};

/// Stands for the file in a command of the settings.
const FILE: &str = "{file}";
pub(crate) const PYTHON: &str = "Python";
/// On Windows `python3` is often the system's hint to install it.
pub(crate) const PYTHONS: &[&str] = if cfg!(windows) { &["python", "py"] } else { &["python3", "python"] };

struct Interpreter {
    language: &'static str,
    extensions: &'static [&'static str],
    /// What runs a file, the one to prefer first; the file comes last.
    commands: &'static [&'static str],
}

const fn runs(language: &'static str, extensions: &'static [&'static str], commands: &'static [&'static str]) -> Interpreter {
    Interpreter { language, extensions, commands }
}

const INTERPRETERS: &[Interpreter] = &[
    runs(PYTHON, &["py", "pyw"], PYTHONS),
    runs("JavaScript", &["js", "mjs", "cjs"], &["node", "bun", "deno run -A"]),
    runs("JavaScript", &["jsx"], &["bun", "tsx", "deno run -A"]),
    runs("TypeScript", &["ts", "mts", "cts"], &["tsx", "bun", "deno run -A", "node"]),
    runs("TypeScript", &["tsx"], &["tsx", "bun", "deno run -A"]),
    runs("Ruby", &["rb"], &["ruby"]),
    runs("PHP", &["php"], &["php"]),
    runs("Lua", &["lua"], &["lua", "luajit"]),
    runs("Perl", &["pl"], &["perl"]),
    runs("Shell", &["sh", "bash"], &["bash", "sh"]),
    runs("Shell", &["zsh"], &["zsh"]),
    runs("Shell", &["fish"], &["fish"]),
    runs("PowerShell", &["ps1"], &["pwsh -File", "powershell -ExecutionPolicy RemoteSigned -File"]),
    runs("Batch", &["bat", "cmd"], &["cmd /c"]),
    runs("Java", &["java"], &["java"]),
    runs("Kotlin", &["kts"], &["kotlinc -script"]),
    runs("Groovy", &["groovy"], &["groovy"]),
    runs("Scala", &["scala", "sc"], &["scala", "scala-cli run"]),
    runs("Clojure", &["clj"], &["clojure -M", "bb"]),
    runs(".NET", &["cs"], &["dotnet run"]),
    runs(".NET", &["fsx"], &["dotnet fsi"]),
    runs("Swift", &["swift"], &["swift"]),
    runs("Zig", &["zig"], &["zig run"]),
    runs("Dart", &["dart"], &["dart run"]),
    runs("R", &["r"], &["Rscript"]),
    runs("Julia", &["jl"], &["julia"]),
    runs("Elixir", &["exs", "ex"], &["elixir"]),
    runs("Haskell", &["hs", "lhs"], &["runghc", "runhaskell"]),
    runs("OCaml", &["ml"], &["ocaml"]),
    runs("Nim", &["nim"], &["nim r"]),
    runs("Crystal", &["cr"], &["crystal run"]),
    runs("D", &["d"], &["rdmd", "dmd -run"]),
    runs("Racket", &["rkt"], &["racket"]),
    runs("Lisp", &["lisp"], &["sbcl --script"]),
    runs("Scheme", &["scm"], &["guile"]),
    runs("Tcl", &["tcl"], &["tclsh"]),
    runs("AWK", &["awk"], &["awk -f"]),
];

/// The words of a `#!` line, without `env` and the folder of the program.
fn shebang(text: &str) -> Option<Vec<String>> {
    let line = text.strip_prefix("#!")?.lines().next()?;
    let mut words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    let bare = |word: &String| file_name_of(word).to_string();

    if words.first().map(bare).as_deref() == Some("env") {
        words.remove(0);
        words.retain(|word| word != "-S");
    }

    let program = words.first().map(bare)?;
    words[0] = program;
    Some(words)
}

/// Python as the project around `file` has it, with what makes its
/// output arrive at once and as UTF-8.
pub(crate) fn python(file: &str, around: &Surroundings) -> CommandSpec {
    let venv = Venv::around(file, around);
    let own = venv.as_ref().and_then(|venv| venv.program("python", around));
    let installed = || PYTHONS.iter().find(|name| (around.find_program)(name).is_some()).unwrap_or(&PYTHONS[0]).to_string();
    let mut command = CommandSpec::new(own.unwrap_or_else(installed));
    command.env = ["PYTHONUNBUFFERED", "PYTHONIOENCODING"].into_iter().zip(["1", "utf-8"]).map(|(name, value)| (name.into(), value.into())).collect();

    if let Some(venv) = venv {
        venv.activate(&mut command, around.search_path);
    }

    command
}

/// The first of `commands` that is installed; the first of all when none
/// is, so that running it says what is missing.
fn choose(commands: &[&str], file: &str, around: &Surroundings) -> CommandSpec {
    let installed = commands.iter().find_map(|command| {
        let mut words = command.split(' ');
        let name = words.next()?;
        let program = own_program(name, file, around).or_else(|| (around.find_program)(name).map(|_| name.to_string()))?;
        Some(CommandSpec::new(program).args(words))
    });
    installed.unwrap_or_else(|| {
        let mut words = commands.first().copied().unwrap_or_default().split(' ');
        CommandSpec::new(words.next().unwrap_or_default()).args(words)
    })
}

/// The words of the user's `command`, with the file where it says so or
/// at the end.
fn own_command(command: &str, file: &str) -> Option<CommandSpec> {
    let mut words = split_command(command).into_iter();
    let program = words.next()?;
    let mut args: Vec<String> = words.collect();

    if args.iter().any(|arg| arg.contains(FILE)) {
        args.iter_mut().for_each(|arg| *arg = arg.replace(FILE, file));
    } else {
        args.push(file.to_string());
    }

    Some(CommandSpec::new(program).args(args))
}

/// A configuration that runs the file at `path` in its folder: with
/// `command` of the settings, else with the interpreter of its language.
/// `None` when nothing is known to run such a file.
pub fn script_config(path: &str, command: Option<&str>, around: &Surroundings) -> Option<RunConfig> {
    let (dir, file, extension) = (parent(path)?, file_name_of(path), extension_of(path));
    let known = INTERPRETERS.iter().find(|interpreter| interpreter.extensions.contains(&extension.as_str()));
    let (language, step) = match (command, known) {
        (Some(command), _) => (known.map(|known| known.language), own_command(command, file)?),
        (None, Some(known)) if known.language == PYTHON => (Some(PYTHON), python(path, around).args([file])),
        (None, Some(known)) => (Some(known.language), choose(known.commands, path, around).args([file])),
        (None, None) => {
            let words = shebang(&(around.read)(path)?)?;
            (None, CommandSpec::new(words[0].clone()).args(words[1..].iter().cloned()).args([file]))
        }
    };
    let mut config = RunConfig::new(file, Action::Run, Toolchain::Script).step(step.cwd(dir));
    config.language = language;
    config.source = Some(path.to_string());
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::tests::with_computer;

    fn shown(path: &str, files: &[(&str, &str)], installed: &[&str]) -> String {
        with_computer(files, installed, |around| script_config(path, None, around)).map(|config| config.steps[0].display()).unwrap_or_default()
    }

    #[test]
    fn a_file_runs_with_the_first_interpreter_that_is_installed() {
        assert_eq!(shown("/w/a/hello.py", &[], PYTHONS), format!("{} hello.py", PYTHONS[0]));
        assert_eq!(shown("/w/a.ts", &[], &["deno", "node"]), "deno run -A a.ts");
        assert_eq!(shown("/w/a.ts", &[("/w/node_modules/.bin/tsx", "")], &["deno", "node"]), "/w/node_modules/.bin/tsx a.ts");
        assert_eq!(shown("/w/a.rb", &[], &[]), "ruby a.rb", "what is missing is named when it is run");
        assert_eq!(shown("/w/main.zig", &[], &["zig"]), "zig run main.zig");
        assert_eq!((shown("/w/notes.txt", &[], &[]), shown("/w/a.json", &[], &[])), (String::new(), String::new()));
        let config = with_computer(&[], &["lua"], |around| script_config("/w/src/a.lua", None, around)).unwrap();
        assert_eq!((config.steps[0].cwd.as_deref(), config.language, config.toolchain), (Some("/w/src"), Some("Lua"), Toolchain::Script));
        assert!(config.program.is_none(), "there is no program for the debugger to start");
    }

    #[test]
    fn python_comes_from_the_environment_of_the_project() {
        let files = [("/w/.venv/pyvenv.cfg", ""), ("/w/.venv/bin/python", "")];
        let config = with_computer(&files, PYTHONS, |around| script_config("/w/app/a.py", None, around)).unwrap();
        assert_eq!(config.steps[0].display(), "/w/.venv/bin/python a.py");
        let env = |name: &str| config.steps[0].env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        assert_eq!((env("PYTHONUNBUFFERED"), env("VIRTUAL_ENV")), (Some("1"), Some("/w/.venv")));
        assert!(env("PATH").unwrap().starts_with("/w/.venv/bin"));
    }

    #[test]
    fn a_first_line_or_the_settings_can_name_the_program() {
        let files = [("/w/bin/tool", "#!/usr/bin/env -S deno run\nlet x;"), ("/w/bin/old", "#! /bin/sh -e\n"), ("/w/bin/data", "text")];
        assert_eq!(shown("/w/bin/tool", &files, &[]), "deno run tool");
        assert_eq!(shown("/w/bin/old", &files, &[]), "sh -e old");
        assert_eq!(shown("/w/bin/data", &files, &[]), "");
        let own = |command: &str| with_computer(&[], &[], |around| script_config("/w/a.odin", Some(command), around)).unwrap();
        assert_eq!(own("odin run {file} -file").steps[0].display(), "odin run a.odin -file");
        assert_eq!(own("odin").steps[0].display(), "odin a.odin");
    }
}
