//! Run configurations the user writes: `.aide/run.toml` of the project.

use crate::ide::Ide;
use aide_runner::{append_custom, parse_custom, CustomConfig, CUSTOM_FILE, CUSTOM_TEMPLATE};

impl Ide {
    fn custom_file(&self) -> Result<String, String> {
        let workspace = self.workspace.as_ref().ok_or("open a project first: run configurations are kept in its .aide folder")?;
        Ok(format!("{}/{CUSTOM_FILE}", workspace.root))
    }

    /// The text of the project's `.aide/run.toml`, when there is one.
    pub(crate) fn custom_configs_text(&self) -> Option<String> {
        self.custom_file().ok().and_then(|file| self.services.fs.read_to_string(&file).ok())
    }

    pub(crate) fn write_custom_file(&mut self, text: &str) -> Result<String, String> {
        let file = self.custom_file()?;
        let folder = file.trim_end_matches("/run.toml");
        let written = self.services.fs.create_dir_all(folder).and_then(|_| self.services.fs.write(&file, text.as_bytes()));
        written.map(|_| file).map_err(|error| error.to_string())
    }

    /// Opens `.aide/run.toml` in an editor tab, creating it with an
    /// explanation of the format first. Saving it reloads the chooser.
    pub fn edit_run_configs(&mut self) -> Result<(), String> {
        let file = match self.custom_configs_text() {
            Some(_) => self.custom_file()?,
            None => self.write_custom_file(CUSTOM_TEMPLATE)?,
        };
        self.open_file(&file).map(|_| ()).map_err(|error| error.to_string())
    }

    /// Adds a configuration to `.aide/run.toml` and selects it.
    pub fn add_run_config(&mut self, entry: CustomConfig) -> Result<String, String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).unwrap_or_default();
        let existing = self.custom_configs_text();
        let text = append_custom(existing.as_deref(), &entry)?;
        let configs = parse_custom(&text, &root)?;
        let added = configs.last().ok_or("nothing was added")?;

        if configs.iter().filter(|config| config.name == added.name).count() > 1 || self.run.config(&added.name).is_some_and(|other| other != added) {
            return Err(format!("a run configuration called `{}` already exists", added.name));
        }

        let name = added.name.clone();
        self.write_custom_file(&text)?;
        self.run.selected = Some(name.clone());
        self.discover_run_configs();
        self.set_status(format!("Added run configuration {name}"));
        Ok(name)
    }

    /// Starts the saved configuration `name` as the file has it now,
    /// without waiting for the configurations to be detected again.
    pub(crate) fn start_saved_config(&mut self, name: &str) -> Result<(), String> {
        let text = self.custom_configs_text().ok_or("the project has no .aide/run.toml")?;
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).unwrap_or_default();
        let saved = aide_runner::parse_custom(&text, &root)?.into_iter().find(|config| config.name == name);
        self.start_config(saved.ok_or_else(|| format!("no saved run configuration is called `{name}`"))?);
        Ok(())
    }

    /// Enter in the Add Run Configuration prompt: the command line is also
    /// the name.
    pub(crate) fn add_run_config_from_prompt(&mut self, line: &str) -> Result<(), String> {
        let command = line.trim().to_string();
        self.add_run_config(CustomConfig { name: command.clone(), command, ..Default::default() }).map(|_| ())
    }

    /// Detects the configurations again when `.aide/run.toml` was saved.
    pub(crate) fn custom_configs_saved(&mut self, path: &str) {
        if self.custom_file().is_ok_and(|file| file == path) {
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
        ide.edit_run_configs().unwrap();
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
}
