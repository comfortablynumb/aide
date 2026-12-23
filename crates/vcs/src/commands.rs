use crate::log::LOG_FORMAT;

pub const STATUS_ARGS: &[&str] = &["status", "--porcelain=v1", "-b", "--untracked-files=all"];

/// Which two states a diff compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffTarget {
    /// Working tree against the last commit.
    Head,
    /// Index against the last commit.
    Staged,
}

/// Arguments of `git diff`; `context` is the number of unchanged lines shown.
pub fn diff_args(target: DiffTarget, context: usize, path: Option<&str>) -> Vec<String> {
    let mut args = vec!["diff".to_string(), "--no-color".to_string(), format!("-U{context}")];
    args.push(if target == DiffTarget::Staged { "--cached".to_string() } else { "HEAD".to_string() });
    push_path(&mut args, path);
    args
}

pub fn log_args(limit: usize, path: Option<&str>) -> Vec<String> {
    let mut args = vec!["log".to_string(), LOG_FORMAT.to_string(), "--date=short".to_string(), format!("-n{limit}")];
    push_path(&mut args, path);
    args
}

/// Commits the index, or with `all` every change to tracked files.
pub fn commit_args(message: &str, all: bool) -> Vec<String> {
    let mut args = vec!["commit".to_string()];

    if all {
        args.push("-a".to_string());
    }

    args.extend(["-m".to_string(), message.to_string()]);
    args
}

/// Puts the index into the last commit, whose message becomes `message`.
pub fn amend_args(message: &str) -> Vec<String> {
    ["commit", "--amend", "-m", message].map(str::to_string).to_vec()
}

pub fn checkout_args(branch: &str, create: bool) -> Vec<String> {
    let mut args = vec!["checkout".to_string()];

    if create {
        args.push("-b".to_string());
    }

    args.push(branch.to_string());
    args
}

pub fn blame_args(path: &str) -> Vec<String> {
    ["blame", "--line-porcelain", "--", path].map(str::to_string).to_vec()
}

fn push_path(args: &mut Vec<String>, path: Option<&str>) {
    if let Some(path) = path {
        args.extend(["--".to_string(), path.to_string()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_command_lines() {
        assert_eq!(diff_args(DiffTarget::Head, 0, Some("a.rs")).join(" "), "diff --no-color -U0 HEAD -- a.rs");
        assert_eq!(diff_args(DiffTarget::Staged, 3, None).join(" "), "diff --no-color -U3 --cached");
        assert_eq!(commit_args("Fix it", true), vec!["commit", "-a", "-m", "Fix it"]);
        assert_eq!(amend_args("Better"), vec!["commit", "--amend", "-m", "Better"]);
        assert_eq!(checkout_args("topic", true).join(" "), "checkout -b topic");
        assert!(log_args(5, Some("x")).join(" ").ends_with("-n5 -- x"));
    }
}
