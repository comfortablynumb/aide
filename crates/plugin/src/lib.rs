//! WebAssembly plugins: a manifest, a capability list and a sandboxed run.
//!
//! A plugin is a core WebAssembly module. It exports `memory` and
//! `aide_run(command) -> status` (0 means success), and may import these
//! functions from module `aide`:
//!
//! | import | capability | meaning |
//! |---|---|---|
//! | `text_len(kind) -> len` / `text_read(kind, ptr)` | `selection.read` (0), `buffer.read` (1), none (2: file path) | read editor text as UTF-8 |
//! | `replace_selection(ptr, len)` | `selection.write` | replace the selected text |
//! | `set_status(ptr, len)` | `status` | show a status bar message |
//! | `log(ptr, len)` | none | write to the plugin log |
//!
//! The module cannot touch files, the network or processes: it only sees
//! what these imports hand over, and runs with a fuel and memory budget.

mod manifest;
mod runtime;

pub use manifest::{Capability, CommandDecl, Manifest};
pub use runtime::{Effect, Input, Plugin};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PluginError {
    #[error("invalid plugin manifest: {0}")]
    Manifest(String),
    #[error("invalid plugin module: {0}")]
    Module(String),
    #[error("plugin failed: {0}")]
    Run(String),
    #[error("plugin needs the `{0}` capability, which its manifest does not request")]
    Denied(&'static str),
}
