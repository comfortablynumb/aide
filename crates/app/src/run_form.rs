//! The Run Configurations dialog: a form per kind of configuration
//! (Cargo, Go, CMake, Make, any command), the kinds of the languages
//! found in the project first, and the saved configurations to change
//! or delete. What is saved goes to `.aide/run.toml`.

use crate::form::{Field, Form, FormButton, FormEvent, FormKind, SideItem};
use crate::ide::Ide;
use crate::run_templates::{self, Template, TEMPLATES};
use aide_runner::{custom_entries, rewrite_custom, CustomConfig, CustomKind};
use std::collections::BTreeMap;

const SAVED: &str = "saved:";
const NEW: &str = "new:";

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
fn common_fields() -> Vec<Field> {
    vec![
        Field::text("cwd", "Working folder", "Folder to run in, relative to the project; empty: the project folder"),
        Field::text("env", "Environment", "Extra variables, e.g. RUST_LOG=debug; PORT=8080"),
    ]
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
fn saved_fields(entry: &CustomConfig) -> Vec<Field> {
    let mut fields = run_templates::command_fields();
    fields.extend(common_fields());
    let values = [
        ("name", entry.name.clone()),
        ("command", entry.command.clone()),
        ("kind", kind_name(entry.kind).to_string()),
        ("build", entry.build.clone().unwrap_or_default()),
        ("program", entry.program.clone().unwrap_or_default()),
        ("cwd", entry.cwd.clone().unwrap_or_default()),
        ("env", show_env(&entry.env)),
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

/// The line under the form: what would run, or what is missing.
fn preview(form: &Form) -> (String, String) {
    match entry_of(form) {
        Ok(entry) => {
            let before = entry.build.as_ref().map(|build| format!("{build}  \u{2192}  ")).unwrap_or_default();
            (format!("Runs: {before}{}", entry.command), String::new())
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

    fn saved_configs(&self) -> Vec<CustomConfig> {
        self.custom_configs_text().and_then(|text| custom_entries(&text).ok()).unwrap_or_default()
    }

    /// The list on the left: the kinds for the project's languages, then
    /// the kinds for any project, the other languages, and what is saved.
    fn run_form_side(&self) -> Vec<SideItem> {
        let detected = self.project_languages();
        let heading = |label: String| SideItem { key: String::new(), label, heading: true };
        let kinds = |language: &'static str| {
            let of_language = TEMPLATES.iter().filter(move |template| template.language == language);
            of_language.map(|template: &Template| SideItem { key: format!("{NEW}{}", template.key), label: template.label.to_string(), heading: false })
        };
        let mut side = Vec::new();
        let others = run_templates::LANGUAGES.iter().filter(|language| !detected.contains(language));

        for (language, note) in detected.iter().map(|language| (language, " \u{2014} in this project")).chain(others.map(|language| (language, ""))) {
            side.push(heading(format!("{language}{note}")));
            side.extend(kinds(language));
        }

        let saved = self.saved_configs();

        if !saved.is_empty() {
            side.push(heading("Saved".to_string()));
            side.extend(saved.iter().map(|entry| SideItem { key: format!("{SAVED}{}", entry.name), label: entry.name.clone(), heading: false }));
        }

        side
    }

    /// Opens the dialog on the first kind of configuration, or on the
    /// saved configuration called `name`.
    pub fn open_run_form(&mut self, name: Option<&str>) -> Result<(), String> {
        self.workspace.as_ref().ok_or("open a project first: run configurations are kept in its .aide folder")?;
        let mut form = Form::new(FormKind::RunConfigs, "Run Configurations");
        form.side = self.run_form_side();
        let wanted = name.map(|name| format!("{SAVED}{name}"));
        let at = form.side.iter().position(|item| !item.heading && wanted.as_ref().is_none_or(|wanted| *wanted == item.key));
        self.show_form(form);
        self.choose_run_form_side(at.ok_or("there is no such run configuration")?);
        Ok(())
    }

    /// Shows the form of the `index`-th entry of the list.
    fn choose_run_form_side(&mut self, index: usize) {
        let saved = self.saved_configs();
        let Some(form) = &mut self.modals.form else {
            return;
        };
        let Some(item) = form.side.get(index).filter(|item| !item.heading) else {
            return;
        };
        let entry = item.key.strip_prefix(SAVED).and_then(|name| saved.iter().find(|entry| entry.name == name));
        let fields = match (entry, item.key.strip_prefix(NEW).and_then(run_templates::find)) {
            (Some(entry), _) => saved_fields(entry),
            (None, Some(template)) => (template.fields)().into_iter().chain(common_fields()).collect(),
            (None, None) => return,
        };
        form.buttons = buttons(entry.is_some());
        form.side_selected = index;
        form.set_fields(fields);
        (form.note, form.error) = preview(form);
        // Nothing is wrong with a form nobody has filled in yet.
        form.error.clear();
    }

    /// Writes the form to `.aide/run.toml`: a new configuration, or the
    /// saved one it was opened on. Returns the configuration's name.
    fn save_run_form(&mut self) -> Result<String, String> {
        let form = self.modals.form.as_ref().ok_or("no dialog is open")?;
        let entry = entry_of(form)?;
        let old = form.side.get(form.side_selected).and_then(|item| item.key.strip_prefix(SAVED)).map(str::to_string);

        match old {
            None => self.add_run_config(entry),
            Some(old) => self.replace_run_config(&old, Some(entry)).map(Option::unwrap_or_default),
        }
    }

    /// Changes (or, without `entry`, deletes) the saved configuration
    /// `old`; returns the name it has now.
    pub fn replace_run_config(&mut self, old: &str, entry: Option<CustomConfig>) -> Result<Option<String>, String> {
        let text = self.custom_configs_text().ok_or("the project has no .aide/run.toml")?;
        let taken = |name: &str| name != old && self.run.config(name).is_some();

        if let Some(name) = entry.as_ref().map(|entry| entry.name.as_str()).filter(|name| taken(name)) {
            return Err(format!("a run configuration called `{name}` already exists"));
        }

        let changed = rewrite_custom(&text, old, entry.as_ref())?;
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).unwrap_or_default();
        aide_runner::parse_custom(&changed, &root)?;
        self.write_custom_file(&changed)?;
        let name = entry.map(|entry| entry.name);
        self.run.selected = name.clone().or_else(|| self.run.selected.take().filter(|selected| selected != old));
        self.discover_run_configs();
        self.set_status(match &name {
            Some(name) => format!("Saved run configuration {name}"),
            None => format!("Deleted run configuration {old}"),
        });
        Ok(name)
    }

    fn press_run_form_button(&mut self, key: &str) -> Result<(), String> {
        match key {
            "cancel" => {}
            "file" => self.edit_run_configs()?,
            "delete" => {
                let old = self
                    .modals
                    .form
                    .as_ref()
                    .and_then(|form| form.side.get(form.side_selected))
                    .and_then(|item| item.key.strip_prefix(SAVED).map(str::to_string));
                self.replace_run_config(&old.ok_or("this configuration is not saved yet")?, None)?;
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
        let fs = MemoryFs::new().with_file("/w/Cargo.toml", "[package]\nname = \"w\"\n").with_file("/w/tools/go.mod", "module tools\n");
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
        assert_eq!(&labels[..5], ["Rust \u{2014} in this project", "Cargo run", "Cargo test", "Cargo command", "Go \u{2014} in this project"]);
        assert!(labels.contains(&"C / C++") && labels.contains(&"Any project") && !labels.contains(&"Saved"));
        assert_eq!((form.side_selected, form.fields[0].key.as_str()), (1, "name"));
        assert!(form.error.is_empty(), "an untouched form shows no complaint");
        assert!(Ide::new(crate::services::test_services(MemoryFs::new())).open_run_form(None).is_err(), "a project is needed");
    }

    #[test]
    fn a_filled_form_shows_its_command_and_is_saved_and_selected() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        fill(&mut ide, "package", "api");
        fill(&mut ide, "args", "--port 8080");
        fill(&mut ide, "env", "RUST_LOG=debug; PORT=1");
        let exe = std::env::consts::EXE_SUFFIX;
        assert_eq!(ide.modals.form.as_ref().unwrap().note, format!("Runs: cargo build -p api  \u{2192}  target/debug/api{exe} --port 8080"));
        fill(&mut ide, "name", "Serve");
        ide.form_key(&KeyPress { key: Key::Enter, modifiers: Modifiers::NONE, text: None });
        assert!(ide.modals.form.is_none(), "saving closes the dialog");
        let entry = &saved(&ide)[0];
        assert_eq!((entry.name.as_str(), entry.build.as_deref(), entry.env["PORT"].as_str()), ("Serve", Some("cargo build -p api"), "1"));
        assert_eq!(entry.program.as_deref(), Some(format!("target/debug/api{exe}").as_str()));
        assert_eq!(ide.run.selected.as_deref(), Some("Serve"));
    }

    #[test]
    fn save_and_run_starts_the_new_configuration_at_once() {
        let mut ide = ide();
        ide.open_run_form(None).unwrap();
        choose(&mut ide, "Go run");
        fill(&mut ide, "cwd", "tools");
        ide.click_form(Some(Target::FormButton(1)));
        assert!(ide.modals.form.is_none());
        let started = ide.run.running.as_ref().map(|config| (config.name.clone(), config.steps[0].cwd.clone()));
        assert_eq!(started, Some(("go run .".to_string(), Some("/w/tools".to_string()))), "it does not wait for the configurations to be detected again");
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
        assert!(ide.modals.form.is_some() && ide.custom_configs_text().is_none());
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
    fn environment_text_is_read_and_written() {
        let env = parse_env(" A=1 ;B = two words; ").unwrap();
        assert_eq!(show_env(&env), "A=1; B=two words");
        assert!(parse_env("=x").is_err() && parse_env("").unwrap().is_empty());
    }
}
