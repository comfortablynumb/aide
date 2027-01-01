//! Git output parsers and command lines. No I/O: the caller runs git.

mod change;
mod commands;
mod conflict;
mod diff;
mod github;
mod ignore;
mod linediff;
mod log;
mod merge3;
mod rebase;
mod rows;
mod stash;
mod status;
mod tags;
mod tree;
mod worktree;

pub use change::{changes, take_lines, touches, Change, Versions};
pub use commands::{amend_args, blame_args, checkout_args, commit_args, diff_args, log_args, DiffTarget, STATUS_ARGS};
pub use conflict::{find_conflicts, Conflict, Keep};
pub use diff::{parse_marks, parse_numstat, FileCount, LineMark, MarkKind};
pub use github::{
    github_remotes, job_log_args, parse_job_log, parse_report, parse_tracking, pull_args, pull_text, put_chosen_first, rerun_args, tracking_args, CiCheck,
    CiState, GitHubReport, LogKind, LogLine, Pull, PullText, Question, Remote, RemoteBranch, Repository, Tracking, CHOSEN_REMOTE, PULL_LOG,
};
pub use ignore::{ignore_addition, ignore_line};
pub use linediff::{count_changes, diff_lines, hunks, DiffLine, LineKind};
pub use log::{parse_blame, parse_branches, parse_log, BlameLine, Branch, Commit, LOG_FORMAT};
pub use merge3::{Chunk, ChunkKind, Lines, Merge3, MergeRow, MergeSide, Source, Taken};
pub use rebase::{PlannedCommit, RebasePlan, Step};
pub use rows::{changed_part, diff_rows, side_by_side, side_starts, DiffRow, SideRow};
pub use stash::{parse_stashes, stash_args, stash_use_args, Operation, Stash, StashUse, STASH_LIST};
pub use status::{parse_status, FileState, Status, StatusEntry};
pub use tags::{parse_tags, tag_args, tag_use_args, Tag, TagUse, TAG_LIST};
pub use tree::{change_tree, paths_of, ChangeNode, ChangeRow, Check};
pub use worktree::{parse_worktrees, worktree_add_args, worktree_folder, Worktree, WORKTREE_LIST};
