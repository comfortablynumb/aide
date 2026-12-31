//! Worktrees: more folders of one repository, each with a branch of its
//! own.

/// A folder of the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub folder: String,
    /// The branch it has checked out, if any.
    pub branch: Option<String>,
}

/// Arguments that list the folders of a repository.
pub const WORKTREE_LIST: [&str; 3] = ["worktree", "list", "--porcelain"];

/// Reads that list; the first one is the main folder.
pub fn parse_worktrees(output: &str) -> Vec<Worktree> {
    let read = |block: &str| {
        let field = |name: &str| block.lines().find_map(|line| line.strip_prefix(name)).map(str::to_string);
        Some(Worktree { folder: field("worktree ")?, branch: field("branch refs/heads/") })
    };
    output.replace("\r\n", "\n").split("\n\n").filter_map(read).collect()
}

/// The folder for the worktree of `branch`, beside the repository `root`.
pub fn worktree_folder(root: &str, branch: &str) -> String {
    let name: String = branch.chars().map(|letter| if letter.is_alphanumeric() || "-_.".contains(letter) { letter } else { '-' }).collect();
    format!("{root}-worktrees/{name}")
}

/// Arguments that make a worktree, with a new branch or one there is.
pub fn worktree_add_args(folder: &str, branch: &str, exists: bool) -> Vec<String> {
    let args: &[&str] = if exists { &["worktree", "add", folder, branch] } else { &["worktree", "add", "-b", branch, folder] };
    args.iter().map(|arg| arg.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_with_their_branches() {
        let output = "worktree D:/w\nHEAD abc\nbranch refs/heads/main\n\nworktree D:/w-worktrees/fix\nHEAD def\nbranch refs/heads/user/fix\n\nworktree D:/x\nHEAD 1\ndetached\n";
        let found = parse_worktrees(output);
        assert_eq!(found.iter().map(|worktree| worktree.branch.as_deref()).collect::<Vec<_>>(), [Some("main"), Some("user/fix"), None]);
        assert_eq!(found[1].folder, "D:/w-worktrees/fix");
    }

    #[test]
    fn a_worktree_goes_beside_the_repository() {
        assert_eq!(worktree_folder("D:/w", "user/fix it"), "D:/w-worktrees/user-fix-it");
        assert_eq!(worktree_add_args("/f", "fix", false).join(" "), "worktree add -b fix /f");
        assert_eq!(worktree_add_args("/f", "fix", true).join(" "), "worktree add /f fix");
    }
}
