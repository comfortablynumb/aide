//! Scripts of `package.json`, `composer.json` and `deno.json`.

use super::{action_of, Project};
use crate::config::{Action, RunConfig};
use aide_process::CommandSpec;
use serde_json::Value;

/// Scripts shown before the others.
const FIRST: [&str; 6] = ["dev", "start", "serve", "test", "build", "preview"];
/// Scripts the package managers run by themselves.
const HOOKS: [&str; 9] = ["install", "preinstall", "postinstall", "prepare", "prepublish", "prepublishOnly", "prepack", "postpack", "dependencies"];

/// The names of the scripts below `key`, those that are used most first.
fn names(json: &Value, key: &str) -> Vec<String> {
    let scripts = json.get(key).and_then(Value::as_object);
    let all: Vec<&String> = scripts.into_iter().flat_map(|scripts| scripts.keys()).collect();
    // `prebuild` and `postbuild` go with `build`.
    let goes_along = |name: &str| ["pre", "post"].iter().any(|start| name.strip_prefix(start).is_some_and(|rest| all.iter().any(|other| *other == rest)));
    let mut names: Vec<String> = all.iter().filter(|name| !HOOKS.contains(&name.as_str()) && !goes_along(name)).map(|name| name.to_string()).collect();
    names.sort_by_key(|name| FIRST.iter().position(|first| first == name).unwrap_or(FIRST.len()));
    names
}

/// The package manager of the project: the one it names, or the one that
/// wrote its lock file.
fn manager(project: &Project, json: &Value) -> &'static str {
    const LOCKS: [(&str, &str); 6] = [
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
        ("package-lock.json", "npm"),
        ("npm-shrinkwrap.json", "npm"),
    ];
    let named = json.get("packageManager").and_then(Value::as_str).and_then(|name| name.split('@').next());
    let lock = || project.above(&LOCKS.map(|(file, _)| file));
    let by_name = named.and_then(|named| LOCKS.iter().find(|(_, manager)| *manager == named));
    let by_lock = || lock().and_then(|lock| LOCKS.iter().find(|(file, _)| lock.ends_with(&format!("/{file}"))));
    by_name.or_else(by_lock).map_or("npm", |(_, manager)| manager)
}

fn script_configs(project: &Project, (language, program, run): (&'static str, &str, &str), names: &[String]) -> Vec<RunConfig> {
    let config = |name: &String| {
        let step = CommandSpec::new(program).args([run, name.as_str()]);
        project.config((language, &format!("{program} {run} {name}"), action_of(name)), step)
    };
    names.iter().map(config).collect()
}

pub(super) fn configs(project: &Project) -> Vec<RunConfig> {
    let json: Value = serde_json::from_str(&project.text()).unwrap_or_default();
    let (names, manager) = (names(&json, "scripts"), manager(project, &json));

    if !names.is_empty() && project.is_installed(manager) {
        return script_configs(project, ("JavaScript", manager, "run"), &names);
    }

    let main = json.get("main").and_then(Value::as_str).unwrap_or("index.js");
    let runs = names.is_empty() && project.has(main.trim_start_matches("./")) && project.is_installed("node");
    runs.then(|| project.command(("JavaScript", &format!("node {main}"), Action::Run))).into_iter().collect()
}

pub(super) fn deno_configs(project: &Project) -> Vec<RunConfig> {
    let json: Value = serde_json::from_str(&project.text()).unwrap_or_default();

    match project.is_installed("deno") {
        true => script_configs(project, ("JavaScript", "deno", "task"), &names(&json, "tasks")),
        false => Vec::new(),
    }
}

pub(super) fn composer_configs(project: &Project) -> Vec<RunConfig> {
    let json: Value = serde_json::from_str(&project.text()).unwrap_or_default();
    // Those called after an event run when it happens.
    let mut names = names(&json, "scripts");
    names.retain(|name| !name.starts_with("pre-") && !name.starts_with("post-"));
    let mut found = if project.is_installed("composer") { script_configs(project, ("PHP", "composer", "run-script"), &names) } else { Vec::new() };

    if project.is_installed("php") {
        found.extend(project.has("artisan").then(|| project.command(("PHP", "php artisan serve", Action::Run))));
        found.extend(project.has("vendor/bin/phpunit").then(|| project.command(("PHP", "php vendor/bin/phpunit --testdox", Action::Test))));
    }

    found
}

#[cfg(test)]
mod tests {
    use super::super::tests::listed;

    #[test]
    fn scripts_run_with_the_package_manager_of_the_project() {
        let scripts = r#"{"scripts":{"zip":"z","build":"b","prebuild":"x","postinstall":"y","test":"t","dev":"d"}}"#;
        let files = [("/w/package.json", scripts), ("/w/web/package.json", scripts), ("/w/pnpm-lock.yaml", "")];
        let found = listed(&files, &["npm", "pnpm"]);
        assert_eq!(
            found[..4],
            ["pnpm run dev: pnpm run dev [/w]", "pnpm run test: pnpm run test [/w]", "pnpm run build: pnpm run build [/w]", "pnpm run zip: pnpm run zip [/w]"]
        );
        assert_eq!((found.len(), found[4].as_str()), (8, "pnpm run dev (web): pnpm run dev [/w/web]"), "the lock file is that of the whole project");
        let named = [("/w/package.json", r#"{"packageManager":"yarn@4.1.0","scripts":{"start":"s"}}"#), ("/w/package-lock.json", "")];
        assert_eq!(listed(&named, &["npm", "yarn"]), ["yarn run start: yarn run start [/w]"]);
        assert!(listed(&[("/w/package.json", "{ not json")], &["npm", "node"]).is_empty());
    }

    #[test]
    fn a_package_without_scripts_runs_its_main_file() {
        let files = [("/w/package.json", r#"{"main":"./app.js"}"#), ("/w/app.js", "")];
        assert_eq!(listed(&files, &["node"]), ["node ./app.js: node ./app.js [/w]"]);
        assert!(listed(&files[..1], &["node"]).is_empty());
    }

    #[test]
    fn php_and_deno_have_scripts_too() {
        let files = [
            ("/w/composer.json", r#"{"scripts":{"post-install-cmd":"x","lint":"y"}}"#),
            ("/w/artisan", ""),
            ("/w/deno.json", r#"{"tasks":{"dev":"deno run main.ts"}}"#),
        ];
        let found = listed(&files, &["composer", "php", "deno"]);
        assert_eq!(
            found,
            ["deno task dev: deno task dev [/w]", "composer run-script lint: composer run-script lint [/w]", "php artisan serve: php artisan serve [/w]"]
        );
    }
}
