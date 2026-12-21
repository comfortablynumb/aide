//! The Run Configurations dialog: a form per kind of configuration
//! (Cargo, Go, CMake, Make, any command), the kinds of the languages
//! found in the project first, and the saved configurations to change
//! or delete. A configuration is saved for this project
//! (`.aide/run.toml`) or for all projects (`run.toml` in the user folder).

use crate::form::{Field, Form, FormButton, FormEvent, FormKind, SideItem};
use crate::ide::Ide;
use crate::run_custom::Scope;
use crate::run_options::Facts;
use crate::run_templates::{self, Template, TEMPLATES};
use aide_runner::{custom_entries, CustomConfig, CustomKind};
use std::collections::BTreeMap;

const SAVED: &str = "saved:";
const NEW: &str = "new:";
const SCOPE: &str = "scope";
/// The group of the tree that holds the saved configurations.
const SAVED_GROUP: &str = "Saved";

fn buttons(saved: bool) -> Vec<FormButton> {
    let button = |key, label, primary| FormButton { key, label, primary };
    let mut buttons = vec![button("file", "Edit run.toml", false)];

    match saved {
        true => buttons.push(button("delete", "Delete", false)),
        false => buttons.push(button("run", "Save and Run", false)),
    }

    buttons.extend([button("cancel", "Cancel", false), button("save", "Save", true)]);
    buttons
}

/// The fields every configuration has, after those of its kind.
fn common_fields(facts: &Facts, language: &str) -> Vec<Field> {
    let labels = [Scope::All, Scope::Project].map(Scope::label);
    let scope = Field::choice(SCOPE, "Applies to", &labels).in_corner();
    let about =
        "All projects: kept in AIDE's user folder. This project: kept in its .aide folder, and used instead of one of the same name kept for all projects";
    let cwd = Field::text("cwd", "Working folder", "The folder the command runs in, relative to the project");
    vec![
        cwd.placeholder("the project folder").offering(facts.folders(language)),
        Field::text("env", "Environment", "Extra variables as NAME=value, separated by semicolons, e.g. PORT=8080; DEBUG=1").placeholder("none"),
        Field { hint: about.to_string(), ..scope },
    ]
}

/// The list entry of a saved configuration: where it is kept and its name.
fn saved_key(scope: Scope, name: &str) -> String {
    format!("{SAVED}{}:{name}", if scope == Scope::All { "a" } else { "p" })
}

fn saved_of(key: &str) -> Option<(Scope, &str)> {
    let (scope, name) = key.strip_prefix(SAVED)?.split_once(':')?;
    Some((if scope == "a" { Scope::All } else { Scope::Project }, name))
}

/// `KEY=value; OTHER=value` as a map.
fn parse_env(text: &str) -> Result<BTreeMap<String, String>, String> {
    let pairs = text.split(';').map(str::trim).filter(|pair| !pair.is_empty());
    let parsed = pairs.map(|pair| match pair.split_once('=') {
        Some((name, value)) if !name.trim().is_empty() => Ok((name.trim().to_string(), value.trim().to_string())),
        _ => Err(format!("Environment: `{pair}` is not NAME=value")),
    });
    parsed.collect()
}

fn show_env(env: &BTreeMap<String, String>) -> String {
    env.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
}

fn kind_name(kind: CustomKind) -> &'static str {
    match kind {
        CustomKind::Run => "run",
        CustomKind::Build => "build",
        CustomKind::Test => "test",
    }
}

/// The form that changes a saved configuration.
fn saved_fields(facts: &Facts, (scope, entry): (Scope, &CustomConfig)) -> Vec<Field> {
    let mut fields = run_templates::command_fields(facts);
    fields.extend(common_fields(facts, run_templates::OTHER));
    let values = [
        ("name", entry.name.clone()),
        ("command", entry.command.clone()),
        ("kind", kind_name(entry.kind).to_string()),
        ("build", entry.build.clone().unwrap_or_default()),
        ("program", entry.program.clone().unwrap_or_default()),
        ("cwd", entry.cwd.clone().unwrap_or_default()),
        ("env", show_env(&entry.env)),
        (SCOPE, scope.label().to_string()),
    ];
    let value = |field: &Field| values.iter().find(|(key, _)| *key == field.key).map(|(_, value)| value.clone()).unwrap_or_default();
    let filled = |field: Field| {
        let value = value(&field);
        field.with(&value)
    };
    fields.into_iter().map(filled).collect()
}

/// The configuration the form describes.
fn entry_of(form: &Form) -> Result<CustomConfig, String> {
    let key = form.side.get(form.side_selected).map(|item| item.key.as_str()).unwrap_or_default();
    let template = key.strip_prefix(NEW).and_then(run_templates::find).unwrap_or(&TEMPLATES[TEMPLATES.len() - 1]);
    let mut entry = (template.build)(form)?;
    let optional = |text: String| Some(text).filter(|text| !text.is_empty());
    entry.cwd = optional(form.value("cwd"));
    entry.env = parse_env(&form.value("env"))?;
    entry.name = optional(form.value("name")).unwrap_or_else(|| entry.command.clone());

    match entry.command.is_empty() {
        true => Err("Fill in what to run".to_string()),
        false => Ok(entry),
    }
}

/// The line under the form: what would run and where it is kept, or
/// what is missing.
fn preview(form: &Form) -> (String, String) {
    match entry_of(form) {
        Ok(entry) => {
            let before = entry.build.as_ref().map(|build| format!("{build}  \u{2192}  ")).unwrap_or_default();
            (format!("Runs: {before}{}   \u{00B7}   saved for {}", entry.command, form.value(SCOPE)), String::new())
        }
        Err(error) => (String::new(), error),
    }
}

impl Ide {
    /// Names of the languages whose project files are in the project.
    fn project_languages(&self) -> Vec<&'static str> {
        let markers = self.workspace.as_ref().map(|workspace| workspace.index.project_markers()).unwrap_or_default();
        let has = |names: &[&str]| markers.iter().any(|marker| names.contains(&aide_workspace::file_name_of(marker)));
        let found = [("Rust", has(&["Cargo.toml"])), ("Go", has(&["go.mod"])), ("C / C++", has(&["CMakeLists.txt", "Makefile"]))];
        found.into_iter().filter(|(_, found)| *found).map(|(language, _)| language).collect()
    }

    pub(crate) fn saved_configs(&self, scope: Scope) -> Vec<CustomConfig> {
        self.custom_configs_text(scope).and_then(|text| custom_entries(&text).ok()).unwrap_or_default()
    }

    /// The saved configurations as entries of the list, each saying
    /// what it applies to: those for all projects, then this project's.
    /// One for all projects that this project has its own of says so.
    fn saved_side(&self) -> Vec<SideItem> {
        let own: Vec<String> = self.saved_configs(Scope::Project).into_iter().map(|entry| entry.name).collect();
        let detail = |scope: Scope, name: &String| match scope == Scope::All && own.contains(name) {
            true => "all projects \u{00B7} replaced here".to_string(),
            false => scope.label().to_string(),
        };
        let entries = |scope: Scope| self.saved_configs(scope).into_iter().map(move |entry| (scope, entry.name));
        let item = |(scope, name): (Scope, String)| SideItem::entry(saved_key(scope, &name), &name, &detail(scope, &name));
        entries(Scope::All).chain(entries(Scope::Project)).map(item).collect()
    }

    /// The tree on the left: the saved configurations, then a group per
    /// language with the kinds a new one can be. The groups of the
    /// languages found in the project come first and are open; those
    /// of the other languages are closed.
    fn run_form_side(&self) -> Vec<SideItem> {
        let detected = self.project_languages();
        let kinds = |language: &'static str| {
            let of_language = TEMPLATES.iter().filter(move |template| template.language == language);
            of_language.map(|template: &Template| SideItem::entry(format!("{NEW}{}", template.key), template.label, ""))
        };
        let saved = self.saved_side();
        let mut side: Vec<SideItem> = (!saved.is_empty()).then(|| SideItem::group(SAVED_GROUP, "", true)).into_iter().chain(saved).collect();
        let found = |language: &&'static str| detected.contains(language);
        let others = run_templates::LANGUAGES.iter().filter(|language| !found(language));

        for language in detected.iter().chain(others) {
            let open = found(language) || *language == run_templates::OTHER;
            side.push(SideItem::group(language, if found(language) { "in this project" } else { "" }, open));
            side.extend(kinds(language));
        }

        side
    }

    /// Opens the dialog on the saved configuration called `name` (this
    /// project's before one kept for all projects); without a name on
    /// the one the toolbar runs when it is a saved one, else on the
    /// first entry of the list.
    pub fn open_run_form(&mut self, name: Option<&str>) -> Result<(), String> {
        self.workspace.as_ref().ok_or("open a project first: run configurations are kept in its .aide folder")?;
        let mut form = Form::new(FormKind::RunConfigs, "Run Configurations");
        form.side = self.run_form_side();
        let current = self.run.current().map(|config| config.name.clone());
        let entries = || form.side.iter().filter(|item| !item.heading);
        // This project's entries come after those for all projects.
        let called = |name: &str| entries().rfind(|item| saved_of(&item.key).is_some_and(|(_, saved)| saved == name));
        let found = match name {
            Some(name) => called(name),
            None => current.and_then(|current| called(&current)).or_else(|| entries().next()),
        };
        let at = found.and_then(|item| form.side.iter().position(|other| other == item));
        self.show_form(form);
        self.choose_run_form_side(at.ok_or("there is no such run configuration")?);
        Ok(())
    }

    /// Shows the form of the `index`-th entry of the list.
    fn choose_run_form_side(&mut self, index: usize) {
        let Some(key) = self.modals.form.as_ref().and_then(|form| form.side.get(index)).filter(|item| !item.heading).map(|item| item.key.clone()) else {
            return;
        };
        let facts = self.run_facts();
        let saved = saved_of(&key).and_then(|(scope, name)| self.saved_configs(scope).into_iter().find(|entry| entry.name == name).map(|entry| (scope, entry)));
        let fields = match (&saved, key.strip_prefix(NEW).and_then(run_templates::find)) {
            (Some((scope, entry)), _) => saved_fields(&facts, (*scope, entry)),
            (None, Some(template)) => {
                let mut fields: Vec<Field> = (template.fields)(&facts).into_iter().chain(common_fields(&facts, template.language)).collect();
                // A package filled in from the project brings its folder along.
                crate::form::fill_linked(&mut fields);
                fields
            }
            (None, None) => return,
        };
        let Some(form) = &mut self.modals.form else {
            return;
        };
        form.buttons = buttons(saved.is_some());
        form.choose_side(index);
        form.set_fields(fields);
        (form.note, form.error) = preview(form);
        // Nothing is wrong with a form nobody has filled in yet.
        form.error.clear();
    }

    /// The saved configuration the form was opened on, and where the
    /// form says to keep what it describes.
    fn run_form_places(&self) -> Result<(Option<(Scope, String)>, Scope), String> {
        let form = self.modals.form.as_ref().ok_or("no dialog is open")?;
        let old = form.side.get(form.side_selected).and_then(|item| saved_of(&item.key)).map(|(scope, name)| (scope, name.to_string()));
        Ok((old, Scope::from_label(&form.value(SCOPE))))
    }

    /// Writes the form to the `run.toml` it is for: a new configuration,
    /// or the saved one it was opened on, moved when its place changed.
    /// Returns the configuration's name.
    fn save_run_form(&mut self) -> Result<String, String> {
        let entry = entry_of(self.modals.form.as_ref().ok_or("no dialog is open")?)?;

        match self.run_form_places()? {
            (None, scope) => self.add_run_config_in(scope, entry),
            (Some((from, old)), scope) if from == scope => self.replace_run_config((scope, &old), Some(entry)).map(Option::unwrap_or_default),
            (Some((from, old)), scope) => {
                let name = self.add_run_config_in(scope, entry)?;
                self.replace_run_config((from, &old), None)?;
                self.run.selected = Some(name.clone());
                self.set_status(format!("Moved run configuration {name} to {}", scope.label()));
                Ok(name)
            }
        }
    }

    fn press_run_form_button(&mut self, key: &str) -> Result<(), String> {
        let (old, scope) = self.run_form_places()?;

        match key {
            "cancel" => {}
            "file" => self.edit_run_configs(scope)?,
            "delete" => {
                let (from, name) = old.ok_or("this configuration is not saved yet")?;
                self.replace_run_config((from, &name), None)?;
            }
            "run" => {
                let name = self.save_run_form()?;
                self.modals.form = None;
                return self.start_saved_config(&name);
            }
            _ => {
                self.save_run_form()?;
            }
        }

        self.modals.form = None;
        Ok(())
    }

    pub(crate) fn run_form_event(&mut self, event: FormEvent) {
        let failed = match event {
            // A form nobody has filled in yet is not complained about.
            FormEvent::Side(index) => return self.choose_run_form_side(index),
            FormEvent::Button(key) => self.press_run_form_button(key).err(),
            _ => None,
        };

        match (&mut self.modals.form, failed) {
            (Some(form), failed) => {
                (form.note, form.error) = preview(form);
                form.error = failed.unwrap_or_else(|| std::mem::take(&mut form.error));
            }
            // The dialog is gone: what went wrong is said in the status bar.
            (None, Some(error)) => self.set_status(error),
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use crate::target::Target;
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::{Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let host = MockProcessHost::new().on("cargo metadata", MockRun::failing("no cargo here", 1));
        let fs = MemoryFs::new()
            .with_file("/w/Cargo.toml", "[package]\nname = \"w\"\n")
            .with_file("/w/tools/go.mod", "module tools\n")
            .with_file("/w/tools/gen/main.go", "package main\n");
        let mut ide = Ide::new(test_services_with(fs, host));
        ide.open_folder("/w").unwrap();
        ide.tick();
        ide
    }

    fn fill(ide: &mut Ide, key: &str, text: &str) {
        let form = ide.modals.form.as_mut().unwrap();
        form.focus = form.fields.iter().position(|field| field.key == key).unwrap();
        ide.form_key(&KeyPress { key: Key::Char('x'), modifiers: Modifiers::NONE, text: Some(text.into()) });
    }

    fn choose(ide: &mut Ide, label: &str) {
        let index = ide.modals.form.as_ref().unwrap().side.iter().position(|item| item.label == label).unwrap();
        ide.click_form(Some(Target::FormSide(index)));
    }

    fn saved(ide: &Ide) -> Vec<CustomConfig> {
        custom_entries(&ide.services.fs.read_to_string("/w/.aide/run.toml").unwrap()).unwrap()
    }

    #[test]
    fn the_kinds_of_the_languages_in_the_project_come_first() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        let form = ide.modals.form.as_ref().unwrap();
        let labels: Vec<&str> = form.side.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(&labels[..5], ["Rust", "Cargo run", "Cargo test", "Cargo command", "Go"]);
        assert!(labels.contains(&"C / C++") && labels.contains(&"Other") && !labels.contains(&"Saved"));
        let group = |label: &str| form.side.iter().find(|item| item.heading && item.label == label).map(|item| (item.open, item.detail.as_str()));
        assert_eq!((group("Rust"), group("Go")), (Some((true, "in this project")), Some((true, "in this project"))));
        assert_eq!((group("C / C++"), group("Other")), (Some((false, "")), Some((true, ""))), "a language the project has not is closed");
        assert_eq!((form.side_selected, form.fields[0].key.as_str()), (1, "name"));
        assert!(form.error.is_empty(), "an untouched form shows no complaint");
        assert!(Ide::new(crate::services::test_services(MemoryFs::new())).open_run_form(None).is_err(), "a project is needed");
    }

    #[test]
    fn a_filled_form_shows_its_command_and_is_saved_and_selected() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        ide.modals.form.as_mut().unwrap().set("package", "api").unwrap();
        fill(&mut ide, "args", "--port 8080");
        fill(&mut ide, "env", "RUST_LOG=debug; PORT=1");
        let exe = std::env::consts::EXE_SUFFIX;
        assert_eq!(
            ide.modals.form.as_ref().unwrap().note,
            format!("Runs: cargo build -p api  \u{2192}  target/debug/api{exe} --port 8080   \u{00B7}   saved for all projects")
        );
        fill(&mut ide, "name", "Serve");
        ide.form_key(&KeyPress { key: Key::Enter, modifiers: Modifiers::NONE, text: None });
        assert!(ide.modals.form.is_none(), "saving closes the dialog");
        assert!(ide.custom_configs_text(Scope::Project).is_none(), "a new configuration is kept for all projects");
        let entry = &ide.saved_configs(Scope::All)[0];
        assert_eq!((entry.name.as_str(), entry.build.as_deref(), entry.env["PORT"].as_str()), ("Serve", Some("cargo build -p api"), "1"));
        assert_eq!(entry.program.as_deref(), Some(format!("target/debug/api{exe}").as_str()));
        assert_eq!(ide.run.selected.as_deref(), Some("Serve"));
    }

    #[test]
    fn save_and_run_starts_the_new_configuration_at_once() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        choose(&mut ide, "Go run");
        let form = ide.modals.form.as_ref().unwrap();
        assert_eq!(
            (form.value("package"), form.value("cwd")),
            ("./gen".to_string(), "tools".to_string()),
            "the project's main package is filled in, with its folder"
        );
        ide.click_form(Some(Target::FormButton(1)));
        assert!(ide.modals.form.is_none());
        let started = ide.run.running.as_ref().map(|config| (config.name.clone(), config.steps[0].cwd.clone()));
        assert_eq!(started, Some(("go run ./gen".to_string(), Some("/w/tools".to_string()))), "it does not wait for the configurations to be detected again");
    }

    #[test]
    fn what_is_wrong_is_said_in_the_dialog_and_nothing_is_saved() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        choose(&mut ide, "Command");
        ide.click_form(Some(Target::FormButton(3)));
        assert_eq!(ide.modals.form.as_ref().unwrap().error, "Fill in what to run");
        fill(&mut ide, "command", "make all");
        fill(&mut ide, "env", "oops");
        assert!(ide.modals.form.as_ref().unwrap().error.contains("`oops` is not NAME=value"));
        ide.click_form(Some(Target::FormButton(3)));
        assert!(ide.modals.form.is_some() && ide.custom_configs_text(Scope::Project).is_none());
    }

    #[test]
    fn a_saved_configuration_is_changed_and_deleted_from_the_dialog() {
        let mut ide = ide();
        ide.add_run_config(CustomConfig { name: "Lint".into(), command: "cargo clippy".into(), kind: CustomKind::Build, ..Default::default() }).unwrap();
        ide.add_run_config(CustomConfig { name: "Docs".into(), command: "cargo doc".into(), ..Default::default() }).unwrap();
        ide.tick();
        ide.open_run_form(Some("Lint")).unwrap();
        let form = ide.modals.form.as_ref().unwrap();
        assert_eq!((form.value("command"), form.value("kind")), ("cargo clippy".to_string(), "build".to_string()));
        assert_eq!(form.buttons.iter().map(|button| button.label).collect::<Vec<_>>(), ["Edit run.toml", "Delete", "Cancel", "Save"]);
        fill(&mut ide, "command", " --all-targets");
        ide.modals.form.as_mut().unwrap().fields[0] = Field::text("name", "Name", "").with("Docs");
        ide.click_form(Some(Target::FormButton(3)));
        assert!(ide.modals.form.as_ref().unwrap().error.contains("already exists"));
        ide.modals.form.as_mut().unwrap().fields[0] = Field::text("name", "Name", "").with("Clippy");
        ide.click_form(Some(Target::FormButton(3)));
        let names = |ide: &Ide| saved(ide).into_iter().map(|entry| (entry.name, entry.command)).collect::<Vec<_>>();
        assert_eq!(names(&ide), [("Clippy".to_string(), "cargo clippy --all-targets".to_string()), ("Docs".to_string(), "cargo doc".to_string())]);
        assert_eq!(ide.run.selected.as_deref(), Some("Clippy"));
        ide.tick();
        ide.open_run_form(Some("Docs")).unwrap();
        ide.click_form(Some(Target::FormButton(1)));
        assert_eq!(names(&ide).len(), 1);
        assert!(ide.modals.form.is_none() && ide.open_run_form(Some("Docs")).is_err());
    }

    #[test]
    fn a_group_of_the_tree_opens_and_closes_and_choosing_an_entry_opens_its_group() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        let at = |ide: &Ide, label: &str| ide.modals.form.as_ref().unwrap().side.iter().position(|item| item.label == label).unwrap();
        let shown = |ide: &Ide, label: &str| ide.modals.form.as_ref().unwrap().side_shown(at(ide, label));
        assert!(shown(&ide, "Cargo run") && shown(&ide, "C / C++") && !shown(&ide, "Make target"));
        let (rust, c) = (at(&ide, "Rust"), at(&ide, "C / C++"));
        ide.click_form(Some(Target::FormSide(rust)));
        ide.click_form(Some(Target::FormSide(c)));
        assert!(!shown(&ide, "Cargo run") && shown(&ide, "Make target"));
        assert_eq!(ide.modals.form.as_ref().unwrap().side_selected, 1, "opening and closing chooses nothing");
        ide.click_form(Some(Target::FormSide(c)));
        ide.paint();
        let drawn = |ide: &Ide, role: &str, label: &str| ide.scene.nodes.iter().any(|node| node.role == role && node.label == label);
        assert!(drawn(&ide, "group", "C / C++") && !drawn(&ide, "category", "Make target") && drawn(&ide, "category", "Go run"));
        ide.drive_form(|form| Ok(FormEvent::Side(form.side.iter().position(|item| item.label == "Make target").unwrap()))).unwrap();
        assert!(shown(&ide, "Make target"), "an entry chosen by name has its group opened");
    }

    #[test]
    fn every_field_has_help_and_says_what_empty_means() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        let kinds: Vec<String> = TEMPLATES.iter().map(|template| template.label.to_string()).collect();

        for kind in kinds {
            choose(&mut ide, &kind);
            let form = ide.modals.form.as_ref().unwrap();

            for field in form.fields.iter().filter(|field| !field.corner) {
                assert!(!field.hint.is_empty() && field.hint.len() <= 90, "{kind}: {} needs a short help", field.label);
                let text = matches!(field.control, crate::form::Control::Text(_));
                assert!(!text || !field.placeholder.is_empty(), "{kind}: {} says nothing when empty", field.label);
            }
        }

        choose(&mut ide, "Cargo command");
        assert_eq!(ide.modals.form.as_ref().unwrap().value("subcommand"), "check");
        choose(&mut ide, "Cargo run");
        ide.paint();
        let text = |ide: &Ide, text: &str| ide.scene.texts.iter().any(|drawn| drawn.spans.iter().any(|span| span.text == text));
        assert!(text(&ide, "Given to the program when it starts, e.g. --port 8080") && text(&ide, "the project folder"));
    }

    #[test]
    fn environment_text_is_read_and_written() {
        let env = parse_env(" A=1 ;B = two words; ").unwrap();
        assert_eq!(show_env(&env), "A=1; B=two words");
        assert!(parse_env("=x").is_err() && parse_env("").unwrap().is_empty());
    }

    #[test]
    fn a_configuration_is_saved_for_all_projects_and_moved_back_to_this_one() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        choose(&mut ide, "Command");
        fill(&mut ide, "command", "make lint");
        ide.modals.form.as_mut().unwrap().set("scope", "all projects").unwrap();
        ide.click_form(Some(Target::FormButton(3)));
        assert!(ide.custom_configs_text(Scope::Project).is_none());
        assert_eq!(ide.saved_configs(Scope::All)[0].command, "make lint");
        ide.tick();
        ide.open_run_form(Some("make lint")).unwrap();
        let form = ide.modals.form.as_ref().unwrap();
        assert_eq!((form.side[0].label.as_str(), form.side[1].label.as_str(), form.side[1].detail.as_str()), ("Saved", "make lint", "all projects"));
        assert_eq!((form.side_selected, form.value("scope")), (1, "all projects".to_string()));
        assert!(form.note.ends_with("saved for all projects"), "{}", form.note);
        ide.modals.form.as_mut().unwrap().set("scope", "this project").unwrap();
        ide.click_form(Some(Target::FormButton(3)));
        assert_eq!((saved(&ide).len(), ide.saved_configs(Scope::All).len()), (1, 0), "it moved");
        assert_eq!((ide.run.selected.as_deref(), ide.status.as_str()), (Some("make lint"), "Moved run configuration make lint to this project"));
    }

    #[test]
    fn saved_configurations_come_first_and_say_what_they_apply_to() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        let scope = ide.modals.form.as_ref().unwrap().fields.iter().find(|field| field.key == "scope").cloned().unwrap();
        assert!(scope.corner && scope.label == "Applies to", "the scope is the field at the top right");
        assert_eq!(ide.modals.form.as_ref().unwrap().value("scope"), "all projects", "a new configuration is for all projects");

        for (scope, command) in [(Scope::All, "make lint"), (Scope::All, "make docs"), (Scope::Project, "make lint --strict")] {
            let name = command.split(" --").next().unwrap().to_string();
            ide.add_run_config_in(scope, CustomConfig { name, command: command.into(), ..CustomConfig::default() }).unwrap();
        }

        ide.tick();
        ide.select_run_config("make lint").unwrap();
        ide.open_run_form(None).unwrap();
        let form = ide.modals.form.as_ref().unwrap();
        let shown: Vec<(&str, &str)> = form.side.iter().take(5).map(|item| (item.label.as_str(), item.detail.as_str())).collect();
        let expected = [
            ("Saved", ""),
            ("make lint", "all projects \u{00B7} replaced here"),
            ("make docs", "all projects"),
            ("make lint", "this project"),
            ("Rust", "in this project"),
        ];
        assert_eq!(shown, expected);
        assert_eq!((form.side_selected, form.value("scope"), form.value("command")), (3, "this project".to_string(), "make lint --strict".to_string()));
    }

    #[test]
    fn fields_list_what_the_project_has_and_a_choice_sets_the_folder_too() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        choose(&mut ide, "Go run");
        let at = |ide: &Ide, key: &str| ide.modals.form.as_ref().unwrap().fields.iter().position(|field| field.key == key).unwrap();
        let cwd = at(&ide, "cwd");
        assert_eq!(ide.modals.form.as_ref().unwrap().fields[cwd].options[0].value, "tools");
        let package = at(&ide, "package");
        ide.click_form(Some(Target::FormField(package)));
        assert_eq!(ide.modals.form.as_ref().unwrap().offered()[0].detail, "in tools");
        ide.click_form(Some(Target::FormOption(0)));
        let form = ide.modals.form.as_ref().unwrap();
        assert_eq!((form.value("package"), form.value("cwd")), ("./gen".to_string(), "tools".to_string()));
        assert!(form.note.starts_with("Runs: go run ./gen"), "{}", form.note);
    }
}
