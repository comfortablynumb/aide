use thiserror::Error;

/// Errors produced by buffer operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TextError {
    #[error("offset {offset} is outside the buffer (length {len})")]
    OutOfBounds { offset: usize, len: usize },
    #[error("this file is not text")]
    NotText,
    #[error("edit ranges overlap or are not sorted")]
    OverlappingEdits,
    #[error("edit range start {start} is after its end {end}")]
    InvertedRange { start: usize, end: usize },
}
