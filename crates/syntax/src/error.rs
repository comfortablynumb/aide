use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyntaxError {
    #[error("grammar `{name}` is incompatible with this Tree-sitter runtime: {reason}")]
    IncompatibleGrammar { name: String, reason: String },
    #[error("invalid query for `{name}`: {reason}")]
    InvalidQuery { name: String, reason: String },
}
