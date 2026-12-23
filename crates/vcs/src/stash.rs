//! Changes put aside, and the merge or rebase that waits to go on.

use serde::Serialize;

/// `git stash list` format: when it was made and what it says.
pub const STASH_LIST: [&str; 3] = ["stash", "list", "--format=%cr%x09%gs"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stash {
    /// 0 is the newest.
    pub index: usize,
    pub age: String,
    pub message: String,
}

pub fn parse_stashes(text: &str) -> Vec<Stash> {
    let stash = |(index, line): (usize, &str)| {
        let (age, message) = line.split_once('\t')?;
        Some(Stash { index, age: age.to_string(), message: message.to_string() })
    };
    text.lines().enumerate().filter_map(stash).collect()
}

/// What to do with a stash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashUse {
    /// Bring the changes back and forget the stash.
    Pop,
    /// Bring the changes back and keep the stash.
    Apply,
    Drop,
}

/// Puts the changes of tracked files aside.
pub fn stash_args(message: &str) -> Vec<String> {
    let mut args = vec!["stash".to_string(), "push".to_string()];

    if !message.trim().is_empty() {
        args.extend(["-m".to_string(), message.trim().to_string()]);
    }

    args
}

pub fn stash_use_args(how: StashUse, index: usize) -> Vec<String> {
    let verb = match how {
        StashUse::Pop => "pop",
        StashUse::Apply => "apply",
        StashUse::Drop => "drop",
    };
    vec!["stash".to_string(), verb.to_string(), format!("stash@{{{index}}}")]
}

/// Something git was asked for that stopped halfway, at a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    /// The files in git's folder that say what waits.
    pub const MARKS: [(&'static str, Operation); 5] = [
        ("rebase-merge", Operation::Rebase),
        ("rebase-apply", Operation::Rebase),
        ("MERGE_HEAD", Operation::Merge),
        ("CHERRY_PICK_HEAD", Operation::CherryPick),
        ("REVERT_HEAD", Operation::Revert),
    ];

    fn verb(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Operation::Merge => "Merging",
            Operation::Rebase => "Rebasing",
            Operation::CherryPick => "Cherry-picking",
            Operation::Revert => "Reverting",
        }
    }

    /// Goes on with the message git has ready, without asking for one.
    pub fn continue_args(self) -> Vec<String> {
        ["-c", "core.editor=true", self.verb(), "--continue"].map(str::to_string).to_vec()
    }

    /// Leaves out the commit it stopped at; a merge has only one.
    pub fn skip_args(self) -> Option<Vec<String>> {
        (self != Operation::Merge).then(|| [self.verb(), "--skip"].map(str::to_string).to_vec())
    }

    pub fn abort_args(self) -> Vec<String> {
        [self.verb(), "--abort"].map(str::to_string).to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stashes_are_numbered_from_the_newest() {
        let stashes = parse_stashes("2 hours ago\tOn main: try\tthis\n3 days ago\tWIP on main: abc First\n");
        assert_eq!((stashes[0].index, stashes[0].age.as_str(), stashes[0].message.as_str()), (0, "2 hours ago", "On main: try\tthis"));
        assert_eq!((stashes.len(), stashes[1].index), (2, 1));
        assert_eq!(stash_use_args(StashUse::Pop, 1).join(" "), "stash pop stash@{1}");
        assert_eq!((stash_args(" ").len(), stash_args("half done").join(" ")), (2, "stash push -m half done".to_string()));
    }

    #[test]
    fn what_waits_goes_on_or_is_given_up() {
        assert_eq!(Operation::Rebase.continue_args().join(" "), "-c core.editor=true rebase --continue");
        assert_eq!((Operation::Merge.skip_args(), Operation::Rebase.skip_args().map(|args| args.join(" "))), (None, Some("rebase --skip".to_string())));
        assert_eq!(Operation::CherryPick.abort_args().join(" "), "cherry-pick --abort");
    }
}
