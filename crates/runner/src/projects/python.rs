//! What a Python project offers: its programs, its tests and the
//! commands of Django.

use super::Project;
use crate::config::{Action, RunConfig};
use crate::local::Venv;
use crate::scripts::{python, PYTHON, PYTHONS};
use aide_workspace::file_name_of;

/// Files a program usually starts from.
const MAINS: [&str; 3] = ["main.py", "app.py", "run.py"];

/// The names below `[project.scripts]` or `[tool.poetry.scripts]`, and
/// that of the project.
fn manifest(text: &str) -> (Vec<String>, Option<String>) {
    let table = text.parse::<toml::Table>().unwrap_or_default();
    let project = table.get("project");
    let poetry = table.get("tool").and_then(|tool| tool.get("poetry"));
    let scripts = [project, poetry].into_iter().flatten().filter_map(|part| part.get("scripts")?.as_table());
    let name = [project, poetry].into_iter().flatten().find_map(|part| part.get("name")?.as_str());
    (scripts.flat_map(|scripts| scripts.keys().cloned()).collect(), name.map(|name| name.replace('-', "_")))
}

/// Whether the project is tested with pytest.
fn has_pytest(project: &Project, text: &str) -> bool {
    let named = [text, &(project.around.read)(&format!("{}/requirements.txt", project.dir)).unwrap_or_default()].iter().any(|text| text.contains("pytest"));
    named || project.has("pytest.ini") || project.has("conftest.py") || project.has("tests/conftest.py")
}

pub(super) fn configs(project: &Project) -> Vec<RunConfig> {
    let venv = Venv::around(project.file, project.around);

    if venv.is_none() && !PYTHONS.iter().any(|name| project.is_installed(name)) {
        return Vec::new();
    }

    let text = (project.around.read)(&format!("{}/pyproject.toml", project.dir)).unwrap_or_default();
    let (scripts, name) = manifest(&text);
    let command = python(project.file, project.around);
    // The name leaves out which Python it is.
    let config = |args: &str, action: Action| project.config((PYTHON, &format!("python {args}"), action), command.clone().args(args.split(' ')));
    let mut found = Vec::new();

    // Programs of the package, once it is installed in its environment.
    for (script, program) in scripts.iter().filter_map(|script| Some((script, venv.as_ref()?.program(script, project.around)?))) {
        found.push(project.config((PYTHON, script, Action::Run), aide_process::CommandSpec { program, ..command.clone() }));
    }

    if project.has("manage.py") {
        found.extend([config("manage.py runserver", Action::Run), config("manage.py test", Action::Test)]);
    }

    found.extend(MAINS.iter().filter(|main| project.has(main)).map(|main| config(main, Action::Run)));
    let package = name.filter(|name| ["", "src/"].iter().any(|folder| project.has(&format!("{folder}{name}/__main__.py"))));
    found.extend(package.map(|name| config(&format!("-m {name}"), Action::Run)));

    if has_pytest(project, &text) {
        found.push(config("-m pytest -v", Action::Test));
    } else if project.has("tests") || project.has("test") || file_name_of(project.file) == "setup.py" {
        found.push(config("-m unittest -v", Action::Test));
    }

    found
}

#[cfg(test)]
mod tests {
    use super::super::tests::listed;
    use super::*;

    #[test]
    fn a_project_offers_its_programs_and_tests() {
        let manifest = "[project]\nname = \"my-tool\"\ndependencies = [\"pytest\"]\n[project.scripts]\ntool = \"my_tool.cli:main\"\nother = \"x:y\"\n";
        let files = [
            ("/w/pyproject.toml", manifest),
            ("/w/main.py", ""),
            ("/w/my_tool/__main__.py", ""),
            ("/w/.venv/pyvenv.cfg", ""),
            ("/w/.venv/bin/python", ""),
            ("/w/.venv/bin/tool", ""),
        ];
        let python = "/w/.venv/bin/python";
        let expected = [
            "tool: /w/.venv/bin/tool [/w]".to_string(),
            format!("python main.py: {python} main.py [/w]"),
            format!("python -m my_tool: {python} -m my_tool [/w]"),
            format!("python -m pytest -v: {python} -m pytest -v [/w]"),
        ];
        assert_eq!(listed(&files, &[]), expected);
        assert!(listed(&files[..3], &[]).is_empty(), "there is no Python at all");
    }

    #[test]
    fn django_and_the_tests_of_python_itself() {
        let python = PYTHONS[0];
        let django = listed(&[("/w/site/manage.py", ""), ("/w/site/requirements.txt", "django")], PYTHONS);
        assert_eq!(
            django,
            [
                format!("python manage.py runserver (site): {python} manage.py runserver [/w/site]"),
                format!("python manage.py test (site): {python} manage.py test [/w/site]"),
            ]
        );
        let plain = listed(&[("/w/requirements.txt", "numpy"), ("/w/tests", "")], PYTHONS);
        assert_eq!(plain, [format!("python -m unittest -v: {python} -m unittest -v [/w]")]);
    }
}
