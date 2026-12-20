use thiserror::Error;

#[derive(Debug, Error)]
pub enum GfxError {
    #[error("no compatible graphics adapter: {0}")]
    NoAdapter(String),
    #[error("graphics device request failed: {0}")]
    Device(String),
    #[error("window error: {0}")]
    Window(String),
    #[error("text rendering failed: {0}")]
    Text(String),
    #[error("screenshot failed: {0}")]
    Readback(String),
}
