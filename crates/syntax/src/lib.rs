//! Tree-sitter host: incremental parsing, highlighting, syntax errors and
//! ad-hoc queries over rope snapshots; and highlighting of data files line
//! by line, without a grammar.

mod error;
mod generic;
mod grammar;
mod highlight;
mod langs;
mod lexical;
mod more_langs;
mod parse;
mod query;
mod rope_text;
mod scopes;
mod sql;

pub use error::SyntaxError;
pub use grammar::{Grammar, GrammarSource};
pub use highlight::{highlight_range, HighlightSpan};
pub use lexical::{extensions_of, lex_line, LexSpan, Lexical};
pub use parse::{apply_changes, parse_rope, syntax_errors, SyntaxIssue};
pub use query::{enclosing_rows, name_at, run_query, run_query_in, QueryCaptureInfo};
pub use scopes::{scopes_at, scopes_in, NamedScope};
pub use sql::{in_block_comment_after, SqlDialect};
pub use tree_sitter::{Language, Node, Tree};
