//! Editor model: documents, views and editing commands. No rendering and no
//! I/O happens here, which keeps the keystroke path short and testable.

mod action;
mod brackets;
mod comment;
mod display;
mod document;
mod editing;
mod expand;
mod folds;
mod indentation;
mod lines;
mod multicursor;
mod names;
mod outline;
mod reparse;
mod search;
mod snippet;
mod transform;
mod typing;
mod view;
mod wrap;

pub use action::{apply_action, EditorAction, Motion};
pub use brackets::matching_bracket;
pub use display::{display_line, display_line_prefix, offset_for_visual_column, visual_column, DisplayLine, StyledRun};
pub use document::{Document, DocumentConfig, LARGE_FILE_BYTES, SYNTAX_SIZE_LIMIT};
pub use expand::Corner;
pub use folds::{can_fold, guides_of, Fold, Folds};
pub use indentation::convert_indent;
pub use outline::{Outline, Scope, MOST_PINNED};
pub use reparse::{ParseJob, ParsedTree, BACKGROUND_PARSE_BYTES};
pub use search::{find_all, find_next, SearchOptions};
pub use snippet::Snippet;
pub use view::{RowAt, View, SCROLL_MARGIN};
pub use wrap::{LineRows, Row, Wrap};
