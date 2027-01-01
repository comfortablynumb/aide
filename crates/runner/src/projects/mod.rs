//! Run configurations of the projects of other languages, read from
//! their files: no program is started to find them, and only those whose
//! tool is installed are offered.

mod dotnet;
mod node;
mod python;
mod tools;

use crate::config::{Action, RunConfig, Toolchain};
use crate::local::{folders, Surroundings};
use aide_process::CommandSpec;
use aide_workspace::{file_name_of, is_inside, parent_of, relative_to};

/// The most projects of a kind that are read, and the most commands one
/// of them offers.
const MOST_PROJECTS: usize = 12;
const MOST_COMMANDS: usize = 30;

/// A project found by one of its files.
struct Project<'a> {
    dir: &'a str,
    /// The file that gives it away.
    file: &'a str,
    around: &'a Surroundings<'a>,
}

/// Projects that go by the same file names.
struct Kind {
    /// File names, or `*.ending`.
    markers: &'static [&'static str],
    /// Whether one inside another counts as a project of its own.
    nests: bool,
    configs: fn(&Project) -> Vec<RunConfig>,
}

const KINDS: &[Kind] = &[
    Kind { markers: &["pyproject.toml", "setup.py", "manage.py", "requirements.txt", "pytest.ini"], nests: false, configs: python::configs },
    Kind { markers: &["package.json"], nests: true, configs: node::configs },
    Kind { markers: &["deno.json"], nests: true, configs: node::deno_configs },
    Kind { markers: &["*.sln", "*.slnx"], nests: false, configs: dotnet::solution_configs },
    Kind { markers: &["*.csproj", "*.fsproj", "*.vbproj"], nests: true, configs: dotnet::configs },
    Kind { markers: &["composer.json"], nests: true, configs: node::composer_configs },
    Kind { markers: tools::MARKERS, nests: false, configs: tools::configs },
];

impl Kind {
    fn has(&self, name: &str) -> bool {
        self.markers.iter().any(|marker| marker.strip_prefix('*').map_or(*marker == name, |ending| name.ends_with(ending)))
    }
}

impl Project<'_> {
    fn text(&self) -> String {
        (self.around.read)(self.file).unwrap_or_default()
    }

    fn has(&self, file: &str) -> bool {
        (self.around.exists)(&format!("{}/{file}", self.dir))
    }

    fn is_installed(&self, program: &str) -> bool {
        (self.around.find_program)(program).is_some()
    }

    /// The nearest of `files` in the project's folder or one above it.
    fn above(&self, files: &[&str]) -> Option<String> {
        let dirs = folders(self.file, self.around.root);
        dirs.into_iter().flat_map(|dir| files.iter().map(move |file| format!("{dir}/{file}"))).find(|path| (self.around.exists)(path))
    }

    /// A configuration called `name`, which also tells the folder unless
    /// it is the open one.
    fn config(&self, (language, name, action): (&'static str, &str, Action), step: CommandSpec) -> RunConfig {
        let name = match relative_to(self.dir, self.around.root) {
            "" => name.to_string(),
            folder => format!("{name} ({folder})"),
        };
        let mut config = RunConfig::new(name, action, Toolchain::Script).step(step.cwd(self.dir));
        config.language = Some(language);
        config
    }

    /// One whose name is its command.
    fn command(&self, (language, command, action): (&'static str, &str, Action)) -> RunConfig {
        let mut words = command.split(' ');
        let step = CommandSpec::new(words.next().unwrap_or_default()).args(words);
        self.config((language, command, action), step)
    }
}

/// The configurations of the projects that `markers` give away, which are
/// in order, the outermost first.
pub(crate) fn configs(markers: &[&String], around: &Surroundings) -> Vec<RunConfig> {
    let mut found = Vec::new();

    for kind in KINDS {
        let mut handled: Vec<&str> = Vec::new();

        for file in markers.iter().filter(|marker| kind.has(file_name_of(marker))) {
            let Some(dir) = parent_of(file) else {
                continue;
            };
            let known = handled.iter().any(|other| if kind.nests { *other == file.as_str() } else { is_inside(dir, other) });

            if known || handled.len() >= MOST_PROJECTS {
                continue;
            }

            let project = Project { dir, file, around };
            handled.push(if kind.nests { file } else { dir });
            found.extend((kind.configs)(&project).into_iter().take(MOST_COMMANDS));
        }
    }

    found
}

/// What a script or task is for, by its name.
fn action_of(name: &str) -> Action {
    let first = name.split([':', '-', '_', '.']).next().unwrap_or(name);

    match first {
        "test" | "tests" | "e2e" | "spec" => Action::Test,
        "build" | "compile" | "bundle" | "lint" | "check" | "typecheck" | "format" | "clean" => Action::Build,
        _ => Action::Run,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::tests::with_computer;

    /// The configurations of a computer with `files`, as `name: command`.
    pub(super) fn listed(files: &[(&str, &str)], installed: &[&str]) -> Vec<String> {
        let mut markers: Vec<String> = files.iter().map(|(path, _)| path.to_string()).collect();
        markers.sort_by_key(|path| path.matches('/').count());
        let configs = with_computer(files, installed, |around| configs(&markers.iter().collect::<Vec<_>>(), around));
        configs.iter().map(|config| format!("{}: {} [{}]", config.name, config.steps[0].display(), config.steps[0].cwd.as_deref().unwrap_or("?"))).collect()
    }

    #[test]
    fn inner_projects_are_told_apart_by_their_folder() {
        let files = [("/w/pom.xml", ""), ("/w/core/pom.xml", ""), ("/w/web/package.json", r#"{"scripts":{"dev":"vite"}}"#)];
        let found = listed(&files, &["mvn", "npm"]);
        assert_eq!(found.iter().filter(|config| config.contains("mvn test")).count(), 1, "a module belongs to the project around it");
        assert!(found.contains(&"npm run dev (web): npm run dev [/w/web]".to_string()));
        assert!(listed(&files, &[]).is_empty(), "nothing is offered without its tool");
    }

    #[test]
    fn a_name_says_what_a_script_does() {
        assert_eq!((action_of("test:unit"), action_of("build"), action_of("dev")), (Action::Test, Action::Build, Action::Run));
        assert_eq!((action_of("type-check"), action_of("testing-page")), (Action::Run, Action::Run));
    }
}
