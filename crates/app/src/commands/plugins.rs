use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
struct RunArgs {
    /// Plugin name from `plugins.list`.
    plugin: String,
    /// Command id from `plugins.list`.
    command: String,
}

fn list(ide: &Ide) -> Value {
    let plugins: Vec<Value> = ide.plugins.plugins.iter().map(|plugin| json!({ "name": plugin.manifest.name, "version": plugin.manifest.version, "description": plugin.manifest.description, "capabilities": plugin.manifest.capabilities, "commands": plugin.manifest.commands })).collect();
    json!({ "plugins": plugins, "log": ide.plugins.log })
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("plugins", "Sandboxed WebAssembly plugins: list them, run their commands, reload them.");
    let all = ToolSpec::new("plugins.list", Level::Read, "Loaded plugins with their capabilities and commands, plus load errors and plugin log lines.");
    registry.add(all, |ide: &mut Ide, _: NoArgs| Ok(list(ide)));
    let run = ToolSpec::new("plugins.run", Level::Edit, "Runs a plugin command on the active editor (its selection and text).");
    registry.add(run, |ide: &mut Ide, args: RunArgs| ide.run_plugin(&args.plugin, &args.command).map_err(ToolError::failed));
    let reload = ToolSpec::new("plugins.reload", Level::Edit, "Reloads plugins from the user and project plugin folders.").command("Reload Plugins");
    registry.add(reload, |ide: &mut Ide, _: NoArgs| {
        ide.load_plugins();
        Ok(list(ide))
    });
}
