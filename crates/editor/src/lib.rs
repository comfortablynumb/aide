//! Editor model: documents, views and editing commands. No rendering and no
//! I/O happens here, which keeps the keystroke path short and testable.

mod action;
mod brackets;
mod comment;
mod display;
mod document;
mod editing;
mod lines;
mod multicursor;
mod reparse;
mod search;
mod transform;
mod typing;
mod view;

pub use action::{apply_action, EditorAction, Motion};
pub use brackets::matching_bracket;
pub use display::{display_line, display_line_prefix, offset_for_visual_column, visual_column, DisplayLine, StyledRun};
pub use document::{Document, DocumentConfig, LARGE_FILE_BYTES, SYNTAX_SIZE_LIMIT};
pub use reparse::{ParseJob, ParsedTree, BACKGROUND_PARSE_BYTES};
pub use search::{find_all, find_next, SearchOptions};
pub use view::View;
