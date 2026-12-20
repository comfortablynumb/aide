//! Tree-sitter host: incremental parsing, highlighting, syntax errors and
//! ad-hoc queries over rope snapshots.

mod error;
mod grammar;
mod highlight;
mod parse;
mod query;
mod rope_text;

pub use error::SyntaxError;
pub use grammar::{Grammar, GrammarSource};
pub use highlight::{highlight_range, HighlightSpan};
pub use parse::{apply_changes, parse_rope, syntax_errors, SyntaxIssue};
pub use query::{enclosing_rows, run_query, run_query_in, QueryCaptureInfo};
pub use tree_sitter::{Language, Node, Tree};
