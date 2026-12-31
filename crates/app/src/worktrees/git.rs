//! What git does for the worktrees, away from the UI thread.

use super::Home;
use crate::vcs::run_git;
use aide_process::ProcessHost;
use aide_vcs::{parse_worktrees, worktree_add_args, worktree_folder, WORKTREE_LIST};
use aide_workspace::normalize_path;

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

/// The worktree of `branch`: the one there is, else a new one beside the
/// repository `root`. `inside` is the path of the project folder in it.
pub(super) fn make(processes: &dyn ProcessHost, (root, inside): (&str, &str), branch: &str) -> Result<Home, String> {
    let home = |top: String| Home { folder: format!("{top}{inside}"), top, branch: branch.to_string() };
    let listed = parse_worktrees(&run_git(processes, root, &words(&WORKTREE_LIST))?);

    if let Some(found) = listed.into_iter().find(|worktree| worktree.branch.as_deref() == Some(branch)) {
        let top = normalize_path(&found.folder);
        return if top == root { Err(format!("{branch} is the branch of the project folder: choose another name")) } else { Ok(home(top)) };
    }

    let exists = run_git(processes, root, &words(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])).is_ok();
    let folder = worktree_folder(root, branch);
    run_git(processes, root, &worktree_add_args(&folder, branch, exists))?;
    Ok(home(folder))
}

/// Commits everything in the worktree when there is a `message`, then
/// merges its branch into the one of `root`.
pub(super) fn merge(processes: &dyn ProcessHost, (root, home): (&str, &Home), message: Option<&str>) -> Result<String, String> {
    if let Some(message) = message {
        run_git(processes, &home.top, &words(&["add", "-A"]))?;
        run_git(processes, &home.top, &words(&["commit", "-m", message]))?;
    }

    crate::git::run_job(processes, root, words(&["merge", "--no-edit", &home.branch]))
}

/// Removes the folder, which git refuses while it holds changes that are
/// not committed, and the branch if it was merged.
pub(super) fn remove(processes: &dyn ProcessHost, (root, home): (&str, &Home)) -> Result<String, String> {
    run_git(processes, root, &words(&["worktree", "remove", &home.top]))?;

    Ok(match run_git(processes, root, &words(&["branch", "-d", &home.branch])) {
        Ok(_) => format!("Removed the worktree and the branch {}, which was merged", home.branch),
        Err(_) => format!("Removed the worktree; the branch {} stays, since it is not merged", home.branch),
    })
}
