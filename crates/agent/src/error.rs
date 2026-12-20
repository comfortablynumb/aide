use thiserror::Error;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed HTTP message: {0}")]
    Http(String),
    #[error("no running AIDE instance was found ({0}); start `aide` first")]
    NoInstance(String),
    #[error("{0}")]
    Other(String),
}
