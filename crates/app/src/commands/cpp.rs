//! Tools for how C and C++ projects are built.

use crate::ide::Ide;
use aide_runner::Variant;
use aide_tools::{Level, NoArgs, Registry, ToolError, ToolSpec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
struct BuildTypeArgs {
    /// `Debug`, `Release`, `RelWithDebInfo`, `MinSizeRel` or the name of a CMake configure preset; the one in use when missing.
    build_type: Option<String>,
    /// Whether programs check themselves for memory errors (address and undefined behaviour sanitizers); as now when missing.
    sanitizers: Option<bool>,
}

#[derive(Serialize)]
struct BuildState {
    build_type: String,
    sanitizers: bool,
    presets: Vec<String>,
    /// The build tree, relative to the project.
    folder: String,
}

pub fn register(registry: &mut Registry<Ide>) {
    let menu = ToolSpec::new("run.build_type", Level::Edit, "Opens the list of build types and CMake presets.").command("Build Type (CMake)...");
    registry.add(menu, |ide: &mut Ide, _: NoArgs| {
        ide.open_build_menu();
        Ok(())
    });
    let toggle = "Turns the checks of C and C++ programs for memory errors on or off: they are built with the address sanitizer (and the one for \
                  undefined behaviour outside Windows) in a build tree of their own.";
    registry.add(ToolSpec::new("run.toggle_sanitizers", Level::Execute, toggle).command("Check for Memory Errors (Sanitizers)"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_checks().map_err(ToolError::failed)
    });
    let set = "Chooses how CMake projects are built and makes the build tree for it (see run.output).";
    registry.add(ToolSpec::new("run.set_build_type", Level::Execute, set), |ide: &mut Ide, args: BuildTypeArgs| {
        let variant = args.build_type.as_deref().map_or_else(|| ide.run.cpp.variant.clone(), Variant::from_name);
        ide.choose_build(variant, args.sanitizers.unwrap_or(ide.run.cpp.sanitize)).map_err(ToolError::failed)
    });
    let state = ToolSpec::new("run.build_state", Level::Read, "How C and C++ projects are built, and the CMake presets there are.");
    registry.add(state, |ide: &mut Ide, _: NoArgs| {
        let options = ide.build_options();
        let build_type = options.variant.name().to_string();
        Ok(BuildState { build_type, sanitizers: options.sanitize, presets: ide.run.cpp.presets.clone(), folder: options.folder() })
    });
    let read = "Runs CMake, or make without building, to learn how the C and C++ files are compiled, and tells clangd.";
    registry.add(ToolSpec::new("c.read_build_flags", Level::Execute, read).command("Read C and C++ Build Flags"), |ide: &mut Ide, _: NoArgs| {
        ide.read_flags_now().map_err(ToolError::failed)
    });
}
