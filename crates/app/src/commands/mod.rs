//! Registration of every command and agent tool. One registration yields the
//! palette entry, the keybinding target and the MCP tool.

mod agent;
mod agent_changes;
mod c_code;
mod compare;
mod coverage;
mod cpp;
mod debug;
mod debug_low;
mod debug_ui;
mod dev;
mod editor;
mod file;
mod file_format;
mod find;
mod form;
mod git_change;
mod git_commit;
mod git_window;
mod github;
mod history;
mod local_history;
mod lsp;
mod merge;
mod merge_view;
mod plugins;
mod profile;
mod project;
mod quickfix;
mod refactor;
mod run;
mod search;
mod terminal;
mod test_list;
mod text;
mod ui;
mod vcs;
mod view;
mod window;
mod workspace;
mod worktrees;

use crate::ide::Ide;
use aide_tools::{Registry, ToolError};

pub(crate) use file::save_all_tabs;
pub(crate) use run::{current_file_config, start_named};
pub(crate) use search::{open_popup, refill_popup, refresh_popup};
pub use text::Position;
pub(crate) use window::{activate_tree_path, toggle_tool_window};
pub(crate) use workspace::resolve_path;

/// Builds the registry with every toolset of the IDE.
pub fn build_registry() -> Registry<Ide> {
    let mut registry = Registry::default();
    editor::register(&mut registry);
    view::register(&mut registry);
    file::register(&mut registry);
    file_format::register(&mut registry);
    search::register(&mut registry);
    window::register(&mut registry);
    workspace::register(&mut registry);
    text::register(&mut registry);
    ui::register(&mut registry);
    run::register(&mut registry);
    test_list::register(&mut registry);
    lsp::register(&mut registry);
    local_history::register(&mut registry);
    merge::register(&mut registry);
    merge_view::register(&mut registry);
    quickfix::register(&mut registry);
    refactor::register(&mut registry);
    compare::register(&mut registry);
    coverage::register(&mut registry);
    c_code::register(&mut registry);
    cpp::register(&mut registry);
    profile::register(&mut registry);
    debug::register(&mut registry);
    plugins::register(&mut registry);
    project::register(&mut registry);
    agent::register(&mut registry);
    agent_changes::register(&mut registry);
    worktrees::register(&mut registry);
    find::register(&mut registry);
    history::register(&mut registry);
    form::register(&mut registry);
    vcs::register(&mut registry);
    git_window::register(&mut registry);
    git_change::register(&mut registry);
    git_commit::register(&mut registry);
    github::register(&mut registry);
    terminal::register(&mut registry);
    registry
}

/// The registry of developer mode: every tool, and the `dev.*` ones.
pub fn build_registry_with_dev() -> Registry<Ide> {
    let mut registry = build_registry();
    dev::register(&mut registry);
    registry
}

/// Converts any displayable error into a tool failure.
pub(crate) fn fail<E: std::fmt::Display>(error: E) -> ToolError {
    ToolError::failed(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_belongs_to_a_declared_toolset() {
        let registry = build_registry();
        assert!(registry.undeclared().is_empty(), "undeclared: {:?}", registry.undeclared());
    }

    #[test]
    fn every_tool_has_a_description_and_object_schema() {
        for tool in build_registry().all() {
            assert!(tool.description.len() > 8, "{} needs a description", tool.name);
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
        }
    }
}
