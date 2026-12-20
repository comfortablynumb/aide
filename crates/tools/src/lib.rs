//! The Toolset Registry. Every IDE action is registered here once and is then
//! reachable as a command palette entry, a keybinding target and an MCP tool.
//! Input schemas are generated from the Rust argument types.

mod catalog;
mod error;
mod registry;
mod spec;

pub use catalog::{toolset_of, Catalog};
pub use error::ToolError;
pub use registry::{Outcome, Registry, Waiter};
pub use schemars::JsonSchema;
pub use spec::{Level, NoArgs, ToolInfo, ToolSpec, ToolsetInfo};
