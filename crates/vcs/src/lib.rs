//! Git output parsers and command lines. No I/O: the caller runs git.

mod commands;
mod conflict;
mod diff;
mod linediff;
mod log;
mod rows;
mod status;
mod tree;

pub use commands::{blame_args, checkout_args, commit_args, diff_args, log_args, DiffTarget, STATUS_ARGS};
pub use conflict::{find_conflicts, Conflict, Keep};
pub use diff::{parse_marks, LineMark, MarkKind};
pub use linediff::{count_changes, diff_lines, hunks, DiffLine, LineKind};
pub use log::{parse_blame, parse_branches, parse_log, BlameLine, Branch, Commit, LOG_FORMAT};
pub use rows::{changed_part, diff_rows, side_by_side, DiffRow, SideRow};
pub use status::{parse_status, FileState, Status, StatusEntry};
pub use tree::{change_tree, paths_of, ChangeNode, ChangeRow, Check};
