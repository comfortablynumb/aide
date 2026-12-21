//! The kinds of run configuration the Run Configurations dialog has a
//! form for: which fields each one asks for and the command they make.

use crate::form::{Field, Form, Suggestion};
use crate::run_options::Facts;
use aide_runner::{CustomConfig, CustomKind};

/// A kind of configuration: its form and what the form turns into.
pub struct Template {
    pub key: &'static str,
    pub label: &'static str,
    /// One of [`LANGUAGES`].
    pub language: &'static str,
    pub fields: fn(&Facts) -> Vec<Field>,
    pub build: fn(&Form) -> Result<CustomConfig, String>,
}

/// The groups of the dialog's list, in the order they are shown when
/// the project has none of them.
pub const LANGUAGES: [&str; 4] = ["Rust", "Go", "C / C++", OTHER];
/// The group of the kinds that are for no language in particular.
pub const OTHER: &str = "Other";

/// Every kind; the last one takes any command.
pub const TEMPLATES: [Template; 9] = [
    Template { key: "cargo-run", label: "Cargo run", language: "Rust", fields: cargo_run_fields, build: cargo_run },
    Template { key: "cargo-test", label: "Cargo test", language: "Rust", fields: cargo_test_fields, build: cargo_test },
    Template { key: "cargo", label: "Cargo command", language: "Rust", fields: cargo_fields, build: cargo },
    Template { key: "go-run", label: "Go run", language: "Go", fields: go_run_fields, build: go_run },
    Template { key: "go-test", label: "Go test", language: "Go", fields: go_test_fields, build: go_test },
    Template { key: "go-build", label: "Go build", language: "Go", fields: go_build_fields, build: go_build },
    Template { key: "cmake", label: "CMake target", language: "C / C++", fields: cmake_fields, build: cmake },
    Template { key: "make", label: "Make target", language: "C / C++", fields: make_fields, build: make },
    Template { key: "command", label: "Command", language: OTHER, fields: command_fields, build: command },
];

pub fn find(key: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|template| template.key == key)
}

fn name_field() -> Field {
    Field::text("name", "Name", "What the configuration is called in the toolbar's list").placeholder("the command it runs")
}

fn args_field() -> Field {
    Field::text("args", "Program arguments", "Given to the program when it starts, e.g. --port 8080").placeholder("none")
}

fn tags_field() -> Field {
    Field::text("tags", "Build tags", "Build constraints to turn on (-tags), separated by commas").placeholder("none")
}

fn features_field(facts: &Facts) -> Field {
    Field::text("features", "Features", "Cargo features to turn on (--features), separated by commas")
        .placeholder("the default ones")
        .offering(facts.features.clone())
}

/// The words that are not empty, joined by spaces.
fn line(words: &[String]) -> String {
    words.iter().filter(|word| !word.is_empty()).cloned().collect::<Vec<_>>().join(" ")
}

/// `flag value` when the field `key` is filled in.
fn flag(form: &Form, flag: &str, key: &str) -> String {
    let value = form.value(key);

    match value.is_empty() {
        true => String::new(),
        false => format!("{flag} {value}"),
    }
}

/// `word` when the switch `key` is on.
fn switch(form: &Form, word: &str, key: &str) -> String {
    if form.is_on(key) {
        word.to_string()
    } else {
        String::new()
    }
}

fn config(command: String, kind: CustomKind) -> CustomConfig {
    CustomConfig { command, kind, ..Default::default() }
}

/// A configuration that builds first and then starts the program the
/// build made, which is also what Debug starts.
fn built_program(build: String, program: &str, args: String) -> CustomConfig {
    CustomConfig { command: line(&[program.to_string(), args]), build: Some(build), program: Some(program.to_string()), ..Default::default() }
}

fn cargo_run_fields(facts: &Facts) -> Vec<Field> {
    vec![
        name_field(),
        Field::text("package", "Package", "The crate to run (-p); a workspace of several crates needs it")
            .placeholder("the crate of the working folder")
            .offering(facts.packages.clone())
            .preset(),
        Field::text("bin", "Binary", "Which program of the crate (--bin), when it has several")
            .placeholder("the crate's only program")
            .offering(facts.bins.clone()),
        features_field(facts),
        Field::check("release", "Release build", "On: optimised, slower to build (--release). Off: a debug build"),
        args_field(),
    ]
}

fn cargo_flags(form: &Form) -> String {
    line(&[flag(form, "-p", "package"), flag(form, "--bin", "bin"), flag(form, "--features", "features"), switch(form, "--release", "release")])
}

/// With the program's name known (binary or package), the program is
/// built and started by itself, so that Debug works on it too.
fn cargo_run(form: &Form) -> Result<CustomConfig, String> {
    let (flags, args) = (cargo_flags(form), form.value("args"));
    let name = Some(form.value("bin")).filter(|bin| !bin.is_empty()).unwrap_or_else(|| form.value("package"));

    if name.is_empty() {
        let after = if args.is_empty() { String::new() } else { format!("-- {args}") };
        return Ok(config(line(&["cargo run".into(), flags, after]), CustomKind::Run));
    }

    let profile = if form.is_on("release") { "release" } else { "debug" };
    let program = format!("target/{profile}/{name}{}", std::env::consts::EXE_SUFFIX);
    Ok(built_program(line(&["cargo build".into(), flags]), &program, args))
}

fn cargo_test_fields(facts: &Facts) -> Vec<Field> {
    vec![
        name_field(),
        Field::text("package", "Package", "The crate whose tests run (-p)").placeholder("every crate").offering(facts.packages.clone()),
        Field::text("filter", "Tests named", "Only the tests whose name contains this text").placeholder("all tests"),
        features_field(facts),
    ]
}

fn cargo_test(form: &Form) -> Result<CustomConfig, String> {
    let words = ["cargo test".into(), flag(form, "-p", "package"), flag(form, "--features", "features"), form.value("filter")];
    Ok(config(line(&words), CustomKind::Test))
}

fn cargo_fields(_: &Facts) -> Vec<Field> {
    let usual = [
        ("check", "compile without making programs"),
        ("build", "compile"),
        ("build --release", "compile optimised"),
        ("clippy --all-targets", "lints"),
        ("fmt", "format the code"),
        ("doc --open", "build the documentation and show it"),
        ("bench", "run the benchmarks"),
        ("update", "update the dependencies"),
        ("clean", "remove what was built"),
    ];
    let usual = usual.iter().map(|(arguments, what)| Suggestion::new(arguments, what)).collect();
    vec![
        name_field(),
        Field::text("subcommand", "Cargo arguments", "What follows `cargo` on the command line, e.g. clippy --all-targets")
            .placeholder("e.g. clippy --all-targets")
            .offering(usual)
            .preset(),
    ]
}

fn cargo(form: &Form) -> Result<CustomConfig, String> {
    let arguments = form.value("subcommand");

    match arguments.is_empty() {
        true => Err("Cargo arguments: say what cargo should do, e.g. clippy".to_string()),
        false => Ok(config(format!("cargo {arguments}"), CustomKind::Build)),
    }
}

fn go_package(form: &Form, default: &str) -> String {
    Some(form.value("package")).filter(|package| !package.is_empty()).unwrap_or_else(|| default.to_string())
}

fn go_run_fields(facts: &Facts) -> Vec<Field> {
    vec![
        name_field(),
        Field::text("package", "Package", "The main package to run, e.g. ./cmd/server")
            .placeholder(". (the working folder)")
            .offering(facts.go_mains.clone())
            .preset(),
        tags_field(),
        args_field(),
    ]
}

fn go_run(form: &Form) -> Result<CustomConfig, String> {
    Ok(config(line(&["go run".into(), flag(form, "-tags", "tags"), go_package(form, "."), form.value("args")]), CustomKind::Run))
}

fn go_test_fields(facts: &Facts) -> Vec<Field> {
    vec![
        name_field(),
        Field::text("package", "Packages", "The packages whose tests run, e.g. ./internal/...")
            .placeholder("./... (every package)")
            .offering(facts.go_packages.clone()),
        Field::text("filter", "Tests matching", "Only the tests whose name matches this pattern (-run), e.g. TestLogin").placeholder("all tests"),
        Field::check("verbose", "Verbose", "On: every test is listed as it runs (-v). Off: only failures"),
        tags_field(),
    ]
}

fn go_test(form: &Form) -> Result<CustomConfig, String> {
    let words = ["go test".into(), switch(form, "-v", "verbose"), flag(form, "-run", "filter"), flag(form, "-tags", "tags"), go_package(form, "./...")];
    Ok(config(line(&words), CustomKind::Test))
}

fn go_build_fields(facts: &Facts) -> Vec<Field> {
    vec![
        name_field(),
        Field::text("package", "Packages", "The packages to build, e.g. ./cmd/server").placeholder("./... (every package)").offering(facts.go_mains.clone()),
        Field::text("output", "Output", "The file the program is written to (-o), e.g. bin/server").placeholder("Go decides"),
        tags_field(),
    ]
}

fn go_build(form: &Form) -> Result<CustomConfig, String> {
    let words = ["go build".into(), flag(form, "-o", "output"), flag(form, "-tags", "tags"), go_package(form, "./...")];
    Ok(config(line(&words), CustomKind::Build))
}

/// The fields of the kinds that build with a tool and may start the
/// program it made.
fn program_fields() -> [Field; 2] {
    [Field::text("program", "Program to run", "The program the build makes, started after it, e.g. build/app").placeholder("none: only build"), args_field()]
}

/// Only builds when no program is named; else builds and starts it.
fn build_then_run(build: String, form: &Form) -> CustomConfig {
    let program = form.value("program");

    match program.is_empty() {
        true => config(build, CustomKind::Build),
        false => built_program(build, &program, form.value("args")),
    }
}

fn cmake_fields(facts: &Facts) -> Vec<Field> {
    let fields = [
        name_field(),
        Field::text("folder", "Build folder", "The folder CMake has configured the project in")
            .placeholder("build")
            .offering(facts.build_folders.clone())
            .preset(),
        Field::text("target", "Target", "The target to build (--target)").placeholder("every target").offering(facts.cmake_targets.clone()),
    ];
    fields.into_iter().chain(program_fields()).collect()
}

fn cmake(form: &Form) -> Result<CustomConfig, String> {
    let folder = Some(form.value("folder")).filter(|folder| !folder.is_empty()).unwrap_or_else(|| "build".to_string());
    Ok(build_then_run(line(&["cmake --build".into(), folder, flag(form, "--target", "target")]), form))
}

fn make_fields(facts: &Facts) -> Vec<Field> {
    let fields = [
        name_field(),
        Field::text("target", "Target", "The target of the Makefile to make").placeholder("the default target").offering(facts.make_targets.clone()),
        Field::text("options", "Make options", "Options and variables for make, e.g. -j8 or CFLAGS=-O2")
            .placeholder("none")
            .offering(vec![Suggestion::new("-j8", "eight jobs at once"), Suggestion::new("-k", "keep going after an error")]),
    ];
    fields.into_iter().chain(program_fields()).collect()
}

fn make(form: &Form) -> Result<CustomConfig, String> {
    Ok(build_then_run(line(&["make".into(), form.value("options"), form.value("target")]), form))
}

/// The form for any command; saved configurations are changed with it.
pub fn command_fields(_: &Facts) -> Vec<Field> {
    vec![
        name_field(),
        Field::text("command", "Command", "The program and its arguments; quote arguments that have spaces").placeholder("e.g. npm run dev"),
        Field {
            hint: "run: started by Run. build: started by Build. test: output read as test results".into(),
            ..Field::choice("kind", "Kind", &["run", "build", "test"])
        },
        Field::text("build", "Build first", "A command run before; the configuration starts only if it succeeds").placeholder("nothing"),
        Field::text("program", "Program to debug", "The program Debug starts, with the command's arguments").placeholder("none: Debug is not offered"),
    ]
}

fn command(form: &Form) -> Result<CustomConfig, String> {
    let kind = match form.value("kind").as_str() {
        "build" => CustomKind::Build,
        "test" => CustomKind::Test,
        _ => CustomKind::Run,
    };
    let optional = |key: &str| Some(form.value(key)).filter(|text| !text.is_empty());
    Ok(CustomConfig { command: form.value("command"), kind, build: optional("build"), program: optional("program"), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::FormKind;

    /// The command the kind `key` makes of a form filled with `values`.
    fn made(key: &str, values: &[(&str, &str)]) -> CustomConfig {
        let template = find(key).unwrap();
        let mut form = Form::new(FormKind::RunConfigs, "");
        let value = |field: &Field| values.iter().find(|(key, _)| *key == field.key).map(|(_, value)| *value).unwrap_or_default();
        form.set_fields(
            (template.fields)(&Facts::default())
                .into_iter()
                .map(|field| {
                    let value = value(&field);
                    field.with(value)
                })
                .collect(),
        );
        (template.build)(&form).unwrap()
    }

    #[test]
    fn cargo_kinds_make_cargo_commands() {
        assert_eq!(made("cargo-run", &[]).command, "cargo run");
        assert_eq!(made("cargo-run", &[("features", "tls"), ("args", "-v")]).command, "cargo run --features tls -- -v");
        let exe = std::env::consts::EXE_SUFFIX;
        let run = made("cargo-run", &[("package", "api"), ("bin", "server"), ("release", "true"), ("args", "--port 80")]);
        assert_eq!(run.build.as_deref(), Some("cargo build -p api --bin server --release"));
        assert_eq!((run.command, run.program), (format!("target/release/server{exe} --port 80"), Some(format!("target/release/server{exe}"))));
        let test = made("cargo-test", &[("package", "api"), ("filter", "parses")]);
        assert_eq!((test.command.as_str(), test.kind), ("cargo test -p api parses", CustomKind::Test));
        assert_eq!(
            (made("cargo", &[("subcommand", "clippy --all-targets")]).command.as_str(), CustomKind::Build),
            ("cargo clippy --all-targets", CustomKind::Build)
        );
        assert!((find("cargo").unwrap().build)(&Form::new(FormKind::RunConfigs, "")).is_err());
    }

    #[test]
    fn go_kinds_make_go_commands() {
        assert_eq!(made("go-run", &[]).command, "go run .");
        assert_eq!(made("go-run", &[("package", "./cmd/api"), ("tags", "dev"), ("args", "-v")]).command, "go run -tags dev ./cmd/api -v");
        assert_eq!(made("go-test", &[("verbose", "true"), ("filter", "TestParse")]).command, "go test -v -run TestParse ./...");
        let build = made("go-build", &[("package", "./cmd/api"), ("output", "bin/api")]);
        assert_eq!((build.command.as_str(), build.kind), ("go build -o bin/api ./cmd/api", CustomKind::Build));
    }

    #[test]
    fn build_tools_only_build_or_build_and_start_the_program() {
        let only = made("cmake", &[("target", "app")]);
        assert_eq!((only.command.as_str(), only.kind, only.build), ("cmake --build build --target app", CustomKind::Build, None));
        let run = made("cmake", &[("folder", "out"), ("program", "out/app"), ("args", "1 2")]);
        assert_eq!((run.build.as_deref(), run.command.as_str(), run.program.as_deref()), (Some("cmake --build out"), "out/app 1 2", Some("out/app")));
        assert_eq!(made("make", &[("options", "-j8"), ("target", "all")]).command, "make -j8 all");
        let any = made("command", &[("command", "npm test"), ("kind", "test"), ("build", "npm ci")]);
        assert_eq!((any.command.as_str(), any.kind, any.build.as_deref(), any.program), ("npm test", CustomKind::Test, Some("npm ci"), None));
    }

    #[test]
    fn every_kind_has_a_name_field_and_belongs_to_a_listed_language() {
        assert!(TEMPLATES.iter().all(|template| (template.fields)(&Facts::default())[0].key == "name" && LANGUAGES.contains(&template.language)));
        assert_eq!(TEMPLATES[TEMPLATES.len() - 1].key, "command");
    }

    #[test]
    fn fields_offer_what_the_project_has() {
        let facts = Facts { packages: vec![Suggestion::new("api", "back/api")], make_targets: vec![Suggestion::new("all", "")], ..Default::default() };
        let offered = |key: &str, field: &str| {
            let fields = (find(key).unwrap().fields)(&facts);
            fields.into_iter().find(|other| other.key == field).unwrap().options.into_iter().map(|option| option.value).collect::<Vec<_>>()
        };
        assert_eq!(offered("cargo-run", "package"), ["api"]);
        assert_eq!(offered("cargo-test", "package"), ["api"]);
        assert_eq!(offered("make", "target"), ["all"]);
        assert!(offered("cargo", "subcommand").contains(&"clippy --all-targets".to_string()));
        assert!(offered("go-run", "package").is_empty() && offered("cargo-run", "args").is_empty());
    }
}
