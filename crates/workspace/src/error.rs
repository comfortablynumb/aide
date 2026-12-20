use thiserror::Error;

#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("{path}: {reason}")]
    Io { path: String, reason: String },
    #[error("{path}: invalid configuration: {reason}")]
    Config { path: String, reason: String },
}

impl WorkspaceError {
    pub fn io(path: &str, error: impl std::fmt::Display) -> Self {
        Self::Io { path: path.to_string(), reason: error.to_string() }
    }

    pub fn config(path: &str, error: impl std::fmt::Display) -> Self {
        Self::Config { path: path.to_string(), reason: error.to_string() }
    }
}
