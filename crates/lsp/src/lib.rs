//! Language Server Protocol client: a transport-independent state machine.
//! The owner feeds it incoming JSON messages and sends what it emits.

mod params;
mod parse;
mod server;
mod setup;
mod types;
mod uri;
mod watching;

pub use params::{
    call_item, code_action, code_action_of_kind, execute_command, formatting, inlay_hints, references, rename, rename_file, text_document,
    text_document_position, workspace_symbol,
};
pub use server::{LanguageServer, LspEvent, Outbox, Pending, Request};
pub use setup::ClientSetup;
pub use types::{
    CallItem, CodeAction, CompletionItem, Diagnostic, DiagnosticSeverity, Fate, FileEdits, InlayHint, Inserts, LspLocation, LspPosition, LspRange,
    SemanticToken, SignatureInfo, SymbolInfo, TextEdit,
};
pub use uri::{path_to_uri, uri_to_path};
pub use watching::{AfterTouch, FilesOnDisk};
