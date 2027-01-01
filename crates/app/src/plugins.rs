//! Plugins: loading from the plugin folders and running their commands.

use crate::ide::Ide;
use aide_plugin::{Capability, Effect, Input, Manifest, Plugin, PluginError};
use aide_text::Edit;

const MAX_LOG: usize = 200;

/// Prefix of the command ids plugins contribute: `plugin:<name>/<command>`.
pub const COMMAND_PREFIX: &str = "plugin:";

#[derive(Default)]
pub struct PluginState {
    pub plugins: Vec<Plugin>,
    /// Load errors and `log` calls of plugins.
    pub log: Vec<String>,
}

impl PluginState {
    fn note(&mut self, line: String) {
        if self.log.len() >= MAX_LOG {
            self.log.remove(0);
        }

        self.log.push(line);
    }

    /// `(title, plugin name, command id)` of every plugin command.
    pub fn commands(&self) -> Vec<(String, String, String)> {
        let entry = |plugin: &Plugin, command: &aide_plugin::CommandDecl| {
            (command.title.clone(), plugin.manifest.name.clone(), format!("{COMMAND_PREFIX}{}/{}", plugin.manifest.name, command.id))
        };
        self.plugins.iter().flat_map(|plugin| plugin.manifest.commands.iter().map(move |command| entry(plugin, command))).collect()
    }
}

impl Ide {
    /// Reloads plugins from `<user dir>/plugins` and, when the folder is
    /// trusted, from `<project>/.aide/plugins`.
    pub fn load_plugins(&mut self) {
        let project = self.workspace.as_ref().filter(|_| self.is_trusted()).map(|workspace| format!("{}/.aide/plugins", workspace.root));
        let user = self.services.user_dir.as_ref().map(|dir| format!("{dir}/plugins"));
        self.plugins.plugins.clear();

        for folder in user.into_iter().chain(project) {
            for name in self.services.fs.read_dir(&folder).unwrap_or_default() {
                self.load_plugin(&format!("{folder}/{name}"));
            }
        }
    }

    fn load_plugin(&mut self, folder: &str) {
        let Ok(source) = self.services.fs.read_to_string(&format!("{folder}/plugin.toml")) else {
            return;
        };
        let fs = self.services.fs.clone();
        let loaded = Manifest::parse(&source).and_then(|manifest| {
            let bytes = fs.read(&format!("{folder}/{}", manifest.wasm)).map_err(|error| PluginError::Module(error.to_string()))?;
            Plugin::new(manifest, &bytes)
        });

        match loaded {
            Ok(plugin) => {
                self.plugins.plugins.retain(|existing| existing.manifest.name != plugin.manifest.name);
                self.plugins.plugins.push(plugin);
            }
            Err(error) => {
                self.plugins.note(format!("{folder}: {error}"));
                self.set_status(format!("Plugin in {folder} was not loaded: {error}"));
            }
        }
    }

    /// What the plugin may see of the active editor.
    fn plugin_input(&self, manifest: &Manifest) -> Input {
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return Input::default();
        };
        let selection = view.selections.primary();
        let allowed = |capability: Capability, text: &dyn Fn() -> String| if manifest.allows(capability) { text() } else { String::new() };
        Input {
            selection: allowed(Capability::SelectionRead, &|| document.rope().slice(selection.start()..selection.end()).to_string()),
            buffer: allowed(Capability::BufferRead, &|| document.buffer().text()),
            path: document.path.clone().unwrap_or_default(),
        }
    }

    /// Runs a plugin command on the active editor and applies its effects.
    pub fn run_plugin(&mut self, name: &str, command: &str) -> Result<(), String> {
        let plugin = self.plugins.plugins.iter().find(|plugin| plugin.manifest.name == name).ok_or_else(|| format!("no plugin is called `{name}`"))?;
        let index = plugin.manifest.command_index(command).ok_or_else(|| format!("plugin `{name}` has no command `{command}`"))?;
        let effects = plugin.run(index, self.plugin_input(&plugin.manifest)).map_err(|error| format!("{name}: {error}"))?;

        for effect in effects {
            match effect {
                Effect::ReplaceSelection(text) => self.replace_primary_selection(text)?,
                Effect::Status(text) => self.set_status(text),
                Effect::Log(text) => self.plugins.note(format!("[{name}] {text}")),
            }
        }

        self.request_redraw();
        Ok(())
    }

    fn replace_primary_selection(&mut self, text: String) -> Result<(), String> {
        let index = self.editors.active.ok_or("no file is open")?;
        let selection = self.editors.active_view().map(|view| view.selections.primary()).ok_or("no file is open")?;
        self.apply_edits_to_tab(index, vec![Edit::new(selection.start(), selection.end(), text)]).map(|_| ()).map_err(|error| error.to_string())
    }

    /// Runs `plugin:<name>/<command>`; `None` when `id` is not a plugin command.
    pub(crate) fn run_plugin_command(&mut self, id: &str) -> Option<Result<(), String>> {
        let (name, command) = id.strip_prefix(COMMAND_PREFIX)?.split_once('/')?;
        Some(self.run_plugin(name, command))
    }
}

#[cfg(test)]
mod tests {
    use crate::ide::Ide;
    use crate::services::test_services_with;
    use aide_editor::EditorAction;
    use aide_process::MockProcessHost;
    use aide_workspace::MemoryFs;

    const MANIFEST: &str =
        "name = \"shout\"\nwasm = \"shout.wat\"\ncapabilities = [\"selection.write\", \"status\"]\n\n[[command]]\nid = \"hi\"\ntitle = \"Say Hi\"\n";
    const MODULE: &str = r#"(module
  (import "aide" "replace_selection" (func $replace (param i32 i32)))
  (import "aide" "set_status" (func $status (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "HI")
  (func (export "aide_run") (param i32) (result i32)
    (call $replace (i32.const 0) (i32.const 2))
    (call $status (i32.const 0) (i32.const 2))
    (i32.const 0)))"#;

    fn ide() -> Ide {
        let fs = MemoryFs::new()
            .with_file("/w/a.txt", "say it loud\n")
            .with_file("/w/.aide/plugins/shout/plugin.toml", MANIFEST)
            .with_file("/w/.aide/plugins/shout/shout.wat", MODULE)
            .with_file("/w/.aide/plugins/broken/plugin.toml", "name = \"broken\"\nwasm = \"missing.wasm\"\n");
        let mut ide = Ide::new(test_services_with(fs, MockProcessHost::new()));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide
    }

    #[test]
    fn loads_project_plugins_and_reports_broken_ones() {
        let ide = ide();
        assert_eq!(ide.plugins.commands(), [("Say Hi".to_string(), "shout".to_string(), "plugin:shout/hi".to_string())]);
        assert!(ide.plugins.log[0].starts_with("/w/.aide/plugins/broken"));
    }

    #[test]
    fn a_plugin_command_edits_the_selection_and_undoes_in_one_step() {
        let mut ide = ide();
        ide.edit(EditorAction::SetCursor { offset: 4, extend: false });
        ide.edit(EditorAction::SetCursor { offset: 6, extend: true });
        ide.run_command("plugin:shout/hi", serde_json::Value::Null).unwrap();
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "say HI loud\n");
        assert_eq!(ide.status, "HI");
        ide.edit(EditorAction::Undo);
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "say it loud\n");
        assert!(ide.run_command("plugin:shout/nope", serde_json::Value::Null).is_err());
    }
}
