//! Run configurations the user writes: `.aide/run.toml` of the project,
//! and `run.toml` of AIDE's user folder for every project.

use crate::ide::Ide;
use aide_runner::{append_custom, parse_custom, CustomConfig, CUSTOM_FILE, CUSTOM_TEMPLATE, SHARED_TEMPLATE};

/// Where a saved configuration is kept: in the project's `.aide`
/// folder, or in AIDE's user folder for every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    Project,
    All,
}

impl Scope {
    pub const BOTH: [Scope; 2] = [Scope::Project, Scope::All];

    /// How the dialog names it.
    pub fn label(self) -> &'static str {
        match self {
            Scope::Project => "this project",
            Scope::All => "all projects",
        }
    }

    pub fn from_label(label: &str) -> Scope {
        if label == Scope::All.label() {
            Scope::All
        } else {
            Scope::Project
        }
    }
}

impl Ide {
    fn project_root(&self) -> Result<String, String> {
        let workspace = self.workspace.as_ref().ok_or("open a project first: run configurations are kept in its .aide folder")?;
        Ok(workspace.root.clone())
    }

    pub(crate) fn custom_file(&self, scope: Scope) -> Result<String, String> {
        match scope {
            Scope::Project => Ok(format!("{}/{CUSTOM_FILE}", self.project_root()?)),
            Scope::All => {
                let folder = self.services.user_dir.as_ref().ok_or("AIDE has no user folder to keep configurations for all projects in")?;
                Ok(format!("{folder}/run.toml"))
            }
        }
    }

    /// The text of the `run.toml` of `scope`, when there is one.
    pub(crate) fn custom_configs_text(&self, scope: Scope) -> Option<String> {
        self.custom_file(scope).ok().and_then(|file| self.services.fs.read_to_string(&file).ok())
    }

    /// What a `run.toml` starts with before it has configurations.
    fn custom_template(scope: Scope) -> &'static str {
        match scope {
            Scope::Project => CUSTOM_TEMPLATE,
            Scope::All => SHARED_TEMPLATE,
        }
    }

    pub(crate) fn write_custom_file(&mut self, scope: Scope, text: &str) -> Result<String, String> {
        let file = self.custom_file(scope)?;
        let folder = file.trim_end_matches("/run.toml");
        let written = self.services.fs.create_dir_all(folder).and_then(|_| self.services.fs.write(&file, text.as_bytes()));
        written.map(|_| file).map_err(|error| error.to_string())
    }

    /// Opens the `run.toml` of `scope` in an editor tab, creating it
    /// with an explanation first. Saving it reloads the chooser.
    pub fn edit_run_configs(&mut self, scope: Scope) -> Result<(), String> {
        let file = match self.custom_configs_text(scope) {
            Some(_) => self.custom_file(scope)?,
            None => self.write_custom_file(scope, Self::custom_template(scope))?,
        };
        self.open_file(&file).map(|_| ()).map_err(|error| error.to_string())
    }

    /// Whether a configuration that was detected, not saved, has `name`.
    pub(crate) fn is_detected_config(&self, name: &str) -> bool {
        self.run.configs.iter().any(|config| config.name == name && config.toolchain != aide_runner::Toolchain::Custom)
    }

    /// Adds a configuration to the project's `.aide/run.toml` and selects it.
    pub fn add_run_config(&mut self, entry: CustomConfig) -> Result<String, String> {
        self.add_run_config_in(Scope::Project, entry)
    }

    /// Adds a configuration to the `run.toml` of `scope` and selects it.
    /// A project may have one of the same name as all projects have: it
    /// is the one used there.
    pub fn add_run_config_in(&mut self, scope: Scope, entry: CustomConfig) -> Result<String, String> {
        let root = self.project_root()?;
        let existing = self.custom_configs_text(scope);
        let text = append_custom(Some(existing.as_deref().unwrap_or(Self::custom_template(scope))), &entry)?;
        let configs = parse_custom(&text, &root)?;
        let name = configs.last().ok_or("nothing was added")?.name.clone();

        if configs.iter().filter(|config| config.name == name).count() > 1 || self.is_detected_config(&name) {
            return Err(format!("a run configuration called `{name}` already exists"));
        }

        self.write_custom_file(scope, &text)?;
        self.run.selected = Some(name.clone());
        self.discover_run_configs();
        self.set_status(format!("Added run configuration {name} for {}", scope.label()));
        Ok(name)
    }

    /// Changes (or, without `entry`, deletes) the configuration `old`
    /// saved for `scope`; returns the name it has now.
    pub fn replace_run_config(&mut self, (scope, old): (Scope, &str), entry: Option<CustomConfig>) -> Result<Option<String>, String> {
        let text = self.custom_configs_text(scope).ok_or_else(|| format!("no run configurations are saved for {}", scope.label()))?;
        let others = aide_runner::custom_entries(&text)?;
        let taken = |name: &str| name != old && (others.iter().any(|other| other.name == name) || self.is_detected_config(name));

        if let Some(name) = entry.as_ref().map(|entry| entry.name.as_str()).filter(|name| taken(name)) {
            return Err(format!("a run configuration called `{name}` already exists"));
        }

        let changed = aide_runner::rewrite_custom(&text, old, entry.as_ref())?;
        parse_custom(&changed, &self.project_root()?)?;
        self.write_custom_file(scope, &changed)?;
        let name = entry.map(|entry| entry.name);
        self.run.selected = name.clone().or_else(|| self.run.selected.take().filter(|selected| selected != old));
        self.discover_run_configs();
        self.set_status(match &name {
            Some(name) => format!("Saved run configuration {name}"),
            None => format!("Deleted run configuration {old}"),
        });
        Ok(name)
    }

    /// Makes the configuration `name` the one the toolbar runs.
    pub fn select_run_config(&mut self, name: &str) -> Result<(), String> {
        self.run.config(name).ok_or_else(|| format!("there is no run configuration called `{name}`"))?;
        self.run.selected = Some(name.to_string());
        self.set_status(format!("Run configuration: {name}"));
        self.request_redraw();
        Ok(())
    }

    /// Starts the saved configuration `name` as the files have it now,
    /// without waiting for the configurations to be detected again.
    pub(crate) fn start_saved_config(&mut self, name: &str) -> Result<(), String> {
        let root = self.project_root()?;
        let texts = Scope::BOTH.into_iter().filter_map(|scope| self.custom_configs_text(scope));
        let saved = texts.filter_map(|text| parse_custom(&text, &root).ok()).flatten().find(|config| config.name == name);
        self.start_config(saved.ok_or_else(|| format!("no saved run configuration is called `{name}`"))?);
        Ok(())
    }

    /// Enter in the Add Run Configuration prompt: the command line is also
    /// the name.
    pub(crate) fn add_run_config_from_prompt(&mut self, line: &str) -> Result<(), String> {
        let command = line.trim().to_string();
        self.add_run_config(CustomConfig { name: command.clone(), command, ..Default::default() }).map(|_| ())
    }

    /// Detects the configurations again when a `run.toml` was saved.
    pub(crate) fn custom_configs_saved(&mut self, path: &str) {
        if Scope::BOTH.into_iter().any(|scope| self.custom_file(scope).is_ok_and(|file| file == path)) {
            self.discover_run_configs();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_runner::CustomKind;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let host = MockProcessHost::new().on("cargo metadata", MockRun::failing("no cargo here", 1));
        let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/w/Cargo.toml", "[package]\nname = \"w\"\n"), host));
        ide.open_folder("/w").unwrap();
        ide.tick();
        ide
    }

    fn names(ide: &Ide) -> Vec<&str> {
        ide.run.configs.iter().map(|config| config.name.as_str()).collect()
    }

    #[test]
    fn added_configurations_are_saved_selected_and_listed_first() {
        let mut ide = ide();
        ide.add_run_config_from_prompt(" echo  hello ").unwrap();
        let lint = CustomConfig { name: "Lint".into(), command: "cargo clippy".into(), kind: CustomKind::Build, cwd: Some("sub".into()), ..Default::default() };
        ide.add_run_config(lint.clone()).unwrap();
        ide.tick();
        assert_eq!(&names(&ide)[..2], ["echo  hello", "Lint"]);
        assert_eq!(ide.run.config("Lint").unwrap().steps[0].cwd.as_deref(), Some("/w/sub"));
        assert_eq!(ide.run.selected.as_deref(), Some("Lint"));
        let saved = ide.services.fs.read_to_string("/w/.aide/run.toml").unwrap();
        assert!(saved.starts_with("# Run configurations") && saved.contains("name = \"Lint\""), "{saved}");
        assert!(ide.add_run_config(lint).unwrap_err().contains("already exists"));
        assert!(ide.add_run_config_from_prompt("  ").unwrap_err().contains("name"));
    }

    #[test]
    fn the_file_is_created_for_editing_and_reloaded_on_save() {
        let mut ide = ide();
        ide.edit_run_configs(Scope::Project).unwrap();
        let tab = ide.editors.active.unwrap();
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/.aide/run.toml"));
        ide.services.fs.write("/w/.aide/run.toml", b"[[configuration]]\nname = \"Mine\"\ncommand = \"make\"\n").unwrap();
        ide.custom_configs_saved("/w/.aide/run.toml");
        ide.tick();
        assert_eq!(names(&ide).first(), Some(&"Mine"));
        ide.services.fs.write("/w/.aide/run.toml", b"[[configuration]]\nname = 3\n").unwrap();
        ide.custom_configs_saved("/w/.aide/run.toml");
        ide.tick();
        assert!(ide.status.contains(".aide/run.toml"), "{}", ide.status);
        assert!(tab < ide.editors.document_tabs().len());
    }

    #[test]
    fn a_configuration_for_all_projects_is_kept_in_the_user_folder_and_a_project_overrides_it() {
        let mut ide = ide();
        let entry = |command: &str| CustomConfig { name: "Lint".into(), command: command.into(), ..Default::default() };
        ide.add_run_config_in(Scope::All, entry("make lint")).unwrap();
        ide.tick();
        let saved = ide.services.fs.read_to_string("/user/run.toml").unwrap();
        assert!(saved.starts_with("# Run configurations for every project") && saved.contains("make lint"), "{saved}");
        assert_eq!((names(&ide)[0], ide.run.config("Lint").unwrap().steps[0].program.as_str()), ("Lint", "make"));
        assert!(ide.add_run_config_in(Scope::All, entry("x")).unwrap_err().contains("already exists"));
        ide.add_run_config(entry("cargo clippy")).unwrap();
        ide.tick();
        assert_eq!(names(&ide).iter().filter(|name| **name == "Lint").count(), 1);
        assert_eq!(ide.run.config("Lint").unwrap().steps[0].program, "cargo", "the project's is the one used");
        ide.start_saved_config("Lint").unwrap();
        assert_eq!(ide.run.running.as_ref().unwrap().steps[0].program, "cargo");
        ide.run.configs.push(aide_runner::RunConfig::new("cargo run", aide_runner::Action::Run, aide_runner::Toolchain::Cargo));
        assert!(ide.add_run_config(CustomConfig { name: "cargo run".into(), command: "x".into(), ..Default::default() }).is_err(), "detected names stay taken");
        ide.edit_run_configs(Scope::All).unwrap();
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/user/run.toml"));
    }
}
