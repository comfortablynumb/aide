use thiserror::Error;

#[derive(Debug, Error)]
pub enum IdeError {
    #[error(transparent)]
    Workspace(#[from] aide_workspace::WorkspaceError),
    #[error("no file is open")]
    NoActiveEditor,
    #[error("{0}")]
    Other(String),
}

impl IdeError {
    pub fn other(message: impl std::fmt::Display) -> Self {
        Self::Other(message.to_string())
    }
}
