//! Run configurations written by the user, kept in `.aide/run.toml` of the
//! project.

use crate::config::{Action, RunConfig, Toolchain};
use crate::discover::Discovery;
use aide_process::CommandSpec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where the user's configurations live, relative to the project folder.
pub const CUSTOM_FILE: &str = ".aide/run.toml";

/// What a new `.aide/run.toml` starts with.
pub const CUSTOM_TEMPLATE: &str = "\
# Run configurations of this project. Each [[configuration]] appears in the
# run configuration chooser of the top bar, before the detected ones.
#
# [[configuration]]
# name = \"Serve\"                      # shown in the chooser
# command = \"cargo run -- --port 8080\" # program and arguments; quote arguments with spaces
# kind = \"run\"                        # run (default), build or test
# cwd = \"services/api\"                # folder to run in, relative to the project (default: the project)
# env = { RUST_LOG = \"debug\" }        # extra environment variables
# build = \"cargo build\"               # runs first; the command starts only if it succeeds
# program = \"target/debug/api\"        # the executable Debug starts (with the command's arguments)
";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CustomKind {
    #[default]
    Run,
    Build,
    Test,
}

/// One `[[configuration]]` of the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomConfig {
    pub name: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "is_run")]
    pub kind: CustomKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

fn is_run(kind: &CustomKind) -> bool {
    *kind == CustomKind::Run
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CustomFile {
    #[serde(default)]
    configuration: Vec<CustomConfig>,
}

/// Splits a command line into program and arguments. Double or single
/// quotes keep spaces together; a backslash is an ordinary character, so
/// Windows paths need no escaping.
pub fn split_command(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quote, mut started) = (Vec::new(), String::new(), None, false);

    for c in line.chars() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '"' | '\'') => (quote, started) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                }

                started = false;
            }
            (_, c) => {
                word.push(c);
                started = true;
            }
        }
    }

    if started {
        words.push(word);
    }

    words
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.chars().nth(1) == Some(':')
}

fn resolve(folder: &str, path: &str) -> String {
    let path = path.replace('\\', "/");

    match is_absolute(&path) {
        true => path,
        false => format!("{folder}/{path}"),
    }
}

/// The command of `line` run in `cwd` with the configuration's variables.
fn step(line: &str, entry: &CustomConfig, cwd: &str) -> Result<CommandSpec, String> {
    let words = split_command(line);
    let (program, args) = words.split_first().ok_or_else(|| format!("configuration `{}` has an empty command", entry.name))?;
    let mut spec = CommandSpec::new(program.clone()).args(args.iter().cloned()).cwd(cwd);
    spec.env = entry.env.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
    Ok(spec)
}

fn to_config(entry: &CustomConfig, root: &str) -> Result<RunConfig, String> {
    if entry.name.trim().is_empty() {
        return Err("a configuration needs a name".to_string());
    }

    let cwd = entry.cwd.as_deref().map_or_else(|| root.to_string(), |cwd| resolve(root, cwd));
    let action = match entry.kind {
        CustomKind::Run => Action::Run,
        CustomKind::Build => Action::Build,
        CustomKind::Test => Action::Test,
    };
    let mut config = RunConfig::new(entry.name.trim(), action, Toolchain::Custom);

    if let Some(build) = &entry.build {
        config.steps.push(step(build, entry, &cwd)?);
    }

    config.steps.push(step(&entry.command, entry, &cwd)?);
    // Debug starts this program with the arguments of the command.
    config.program = entry.program.as_deref().map(|program| resolve(&cwd, program));
    Ok(config)
}

/// The configurations of a `.aide/run.toml` of the project at `root`.
pub fn parse_custom(text: &str, root: &str) -> Result<Vec<RunConfig>, String> {
    let file: CustomFile = toml::from_str(text).map_err(|error| format!("{CUSTOM_FILE}: {}", error.message()))?;
    file.configuration.iter().map(|entry| to_config(entry, root).map_err(|error| format!("{CUSTOM_FILE}: {error}"))).collect()
}

/// `text` (the file, or nothing yet) with `entry` added at its end.
pub fn append_custom(text: Option<&str>, entry: &CustomConfig) -> Result<String, String> {
    let block = toml::to_string(&CustomFile { configuration: vec![entry.clone()] }).map_err(|error| error.to_string())?;
    let existing = text.unwrap_or(CUSTOM_TEMPLATE).trim_end();
    Ok(format!("{existing}\n\n{}\n", block.trim_end()))
}

/// The configurations of a `.aide/run.toml` as they are written.
pub fn custom_entries(text: &str) -> Result<Vec<CustomConfig>, String> {
    let file: CustomFile = toml::from_str(text).map_err(|error| format!("{CUSTOM_FILE}: {}", error.message()))?;
    Ok(file.configuration)
}

/// `text` with the configuration called `name` replaced by `replacement`,
/// or removed when there is none. The comment lines the file starts with
/// are kept; the configurations are written anew.
pub fn rewrite_custom(text: &str, name: &str, replacement: Option<&CustomConfig>) -> Result<String, String> {
    let mut entries = custom_entries(text)?;
    let at = entries.iter().position(|entry| entry.name == name).ok_or_else(|| format!("{CUSTOM_FILE} has no configuration called `{name}`"))?;

    match replacement {
        Some(entry) => entries[at] = entry.clone(),
        None => {
            entries.remove(at);
        }
    }

    let header: Vec<&str> = text.lines().take_while(|line| line.starts_with('#') || line.trim().is_empty()).collect();
    let blocks = entries.iter().map(|entry| toml::to_string(&CustomFile { configuration: vec![entry.clone()] }).map(|block| block.trim_end().to_string()));
    let blocks: Vec<String> = blocks.collect::<Result<_, _>>().map_err(|error| error.to_string())?;
    let header = header.join("\n");
    let parts = std::iter::once(header.trim_end().to_string()).chain(blocks).filter(|part| !part.is_empty());
    Ok(format!("{}\n", parts.collect::<Vec<_>>().join("\n\n")))
}

/// Puts the user's configurations before the detected ones; a file that
/// cannot be read becomes a warning.
pub fn with_custom(mut discovery: Discovery, text: Option<&str>, root: &str) -> Discovery {
    match text.map(|text| parse_custom(text, root)) {
        Some(Ok(mut custom)) => {
            custom.append(&mut discovery.configs);
            discovery.configs = custom;
        }
        Some(Err(warning)) => discovery.warnings.insert(0, warning),
        None => {}
    }

    discovery
}

/// What starts the file of the configurations kept for every project.
pub const SHARED_TEMPLATE: &str = "# Run configurations for every project (this file is in AIDE's user folder).\n\
# A configuration of the same name in a project's .aide/run.toml is used instead.\n\
# Folders (cwd, program) are relative to the project that is open.\n";

/// Puts the user's configurations before the detected ones: those of
/// the project first, then those kept for every project. A project's
/// configuration hides one of the same name kept for every project.
pub fn with_layers(discovery: Discovery, project: Option<&str>, shared: Option<&str>, root: &str) -> Discovery {
    let detected = discovery.warnings.len();
    let mut found = with_custom(discovery, shared, root);
    let said = found.warnings.len() - detected;

    for warning in found.warnings.iter_mut().take(said) {
        *warning = warning.replacen(CUSTOM_FILE, "run.toml for all projects", 1);
    }

    let own = project.and_then(|text| custom_entries(text).ok()).unwrap_or_default();
    found.configs.retain(|config| config.toolchain != Toolchain::Custom || !own.iter().any(|entry| entry.name == config.name));
    with_custom(found, project, root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_command_lines_with_quotes() {
        assert_eq!(split_command("cargo run -- --name \"two words\" 'x y' \"\""), ["cargo", "run", "--", "--name", "two words", "x y", ""]);
        assert_eq!(split_command("  C:\\tools\\app.exe  a\"b c\"d "), ["C:\\tools\\app.exe", "ab cd"]);
        assert!(split_command("   ").is_empty());
    }

    #[test]
    fn reads_configurations() {
        let text = "[[configuration]]\nname = \"Serve\"\ncommand = \"./api --port 8080\"\ncwd = \"services/api\"\nenv = { LOG = \"debug\" }\n\
                    build = \"make api\"\nprogram = \"bin/api\"\n\n[[configuration]]\nname = \"Lint\"\ncommand = \"cargo clippy\"\nkind = \"build\"\n";
        let configs = parse_custom(text, "/w").unwrap();
        let serve = &configs[0];
        assert_eq!((serve.name.as_str(), serve.action, serve.toolchain), ("Serve", Action::Run, Toolchain::Custom));
        assert_eq!(serve.steps.iter().map(CommandSpec::display).collect::<Vec<_>>(), ["make api", "./api --port 8080"]);
        assert_eq!((serve.steps[1].cwd.as_deref(), serve.program.as_deref()), (Some("/w/services/api"), Some("/w/services/api/bin/api")));
        assert_eq!(serve.steps[0].env, vec![("LOG".to_string(), "debug".to_string())]);
        assert_eq!((configs[1].action, configs[1].steps[0].cwd.as_deref(), configs[1].program.as_deref()), (Action::Build, Some("/w"), None));
        assert!(parse_custom(CUSTOM_TEMPLATE, "/w").unwrap().is_empty(), "the template is only comments");
    }

    #[test]
    fn reports_mistakes_and_appends_entries() {
        assert!(parse_custom("[[configuration]]\nname = \"x\"\ncommand = \" \"\n", "/w").unwrap_err().contains("empty command"));
        assert!(parse_custom("[[configuration]]\nname = \"x\"\ncommand = \"a\"\ncolour = 1\n", "/w").unwrap_err().contains("colour"));
        let entry = CustomConfig { name: "Run it".into(), command: "go run .".into(), cwd: Some("cmd".into()), ..Default::default() };
        let once = append_custom(None, &entry).unwrap();
        assert!(once.starts_with("# Run configurations") && once.ends_with("cwd = \"cmd\"\n"), "{once}");
        let twice =
            append_custom(Some(&once), &CustomConfig { name: "Vet".into(), command: "go vet".into(), kind: CustomKind::Build, ..Default::default() }).unwrap();
        let names: Vec<String> = parse_custom(&twice, "/w").unwrap().into_iter().map(|config| config.name).collect();
        assert_eq!(names, ["Run it", "Vet"]);
        let found = with_custom(
            Discovery { configs: vec![RunConfig::new("cargo run", Action::Run, Toolchain::Cargo)], warnings: vec![], presets: vec![] },
            Some(&twice),
            "/w",
        );
        assert_eq!(found.configs.iter().map(|config| config.name.as_str()).collect::<Vec<_>>(), ["Run it", "Vet", "cargo run"]);
        assert_eq!(with_custom(Discovery::default(), Some("nonsense"), "/w").warnings.len(), 1);
    }

    #[test]
    fn the_project_comes_first_and_hides_what_all_projects_have_under_the_same_name() {
        let entry = |name: &str, command: &str| CustomConfig { name: name.into(), command: command.into(), ..Default::default() };
        let shared = append_custom(Some(&append_custom(Some(SHARED_TEMPLATE), &entry("Lint", "make lint")).unwrap()), &entry("Fmt", "make fmt")).unwrap();
        let project = append_custom(None, &entry("Lint", "cargo clippy")).unwrap();
        let detected = || Discovery { configs: vec![RunConfig::new("cargo run", Action::Run, Toolchain::Cargo)], warnings: vec![], presets: vec![] };
        let found = with_layers(detected(), Some(&project), Some(&shared), "/w");
        let shown: Vec<(&str, &str)> =
            found.configs.iter().map(|config| (config.name.as_str(), config.steps.first().map_or("", |step| step.program.as_str()))).collect();
        assert_eq!(shown, [("Lint", "cargo"), ("Fmt", "make"), ("cargo run", "")]);
        assert_eq!(with_layers(detected(), None, Some(&shared), "/w").configs.len(), 3);
        let broken = with_layers(detected(), Some("nonsense"), Some("more nonsense"), "/w");
        assert!(broken.warnings[0].starts_with(CUSTOM_FILE) && broken.warnings[1].starts_with("run.toml for all projects"), "{:?}", broken.warnings);
    }

    #[test]
    fn a_configuration_is_replaced_or_removed_and_the_leading_comments_stay() {
        let entry = |name: &str, command: &str| CustomConfig { name: name.into(), command: command.into(), ..Default::default() };
        let text = append_custom(Some(&append_custom(None, &entry("One", "make one")).unwrap()), &entry("Two", "make two")).unwrap();
        let changed = rewrite_custom(&text, "One", Some(&CustomConfig { kind: CustomKind::Build, ..entry("First", "make 1") })).unwrap();
        assert!(changed.starts_with("# Run configurations"), "{changed}");
        let names = |text: &str| custom_entries(text).unwrap().into_iter().map(|entry| (entry.name, entry.command)).collect::<Vec<_>>();
        assert_eq!(names(&changed), [("First".to_string(), "make 1".to_string()), ("Two".to_string(), "make two".to_string())]);
        let removed = rewrite_custom(&changed, "Two", None).unwrap();
        assert_eq!(names(&removed).len(), 1);
        assert!(rewrite_custom(&removed, "Two", None).unwrap_err().contains("no configuration called `Two`"));
        assert_eq!(rewrite_custom("[[configuration]]\nname = \"x\"\ncommand = \"y\"\n", "x", None).unwrap(), "\n");
    }
}
