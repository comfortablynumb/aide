//! What a pull request is made of.

/// Arguments of git that list the commits of a pull request, after which
/// the range comes: the subject, then the rest of the message.
pub const PULL_LOG: [&str; 3] = ["log", "--reverse", "--format=%s%x1f%b%x1e"];

/// The title and the description that a pull request starts from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullText {
    pub title: String,
    pub body: String,
}

/// A branch as a title: `fix/login-page` as `Login page`.
fn title_of(branch: &str) -> String {
    let words = branch.rsplit('/').next().unwrap_or(branch).replace(['-', '_'], " ");
    let mut letters = words.trim().chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// What the commits of a branch, listed by [`PULL_LOG`], say: one speaks
/// for itself, several become a list.
pub fn pull_text(commits: &str, branch: &str) -> PullText {
    let commits: Vec<(&str, &str)> = commits.split('\u{1e}').filter_map(|commit| commit.trim().split_once('\u{1f}')).collect();

    match commits[..] {
        [(subject, body)] => PullText { title: subject.to_string(), body: body.trim().to_string() },
        _ => PullText { title: title_of(branch), body: commits.iter().map(|(subject, _)| format!("- {subject}")).collect::<Vec<_>>().join("\n") },
    }
}

/// Arguments of `gh` that open a pull request of the branch that is
/// checked out; the description is read from the input.
pub fn pull_args(title: &str, base: &str, draft: bool) -> Vec<String> {
    let mut args = ["pr", "create", "--title", title, "--body-file", "-", "--base", base].map(str::to_string).to_vec();
    args.extend(draft.then(|| "--draft".to_string()));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_commit_speaks_for_itself_and_several_become_a_list() {
        let one = pull_text("Fix the login\u{1f}It asked twice.\n\nCloses #3\n\u{1e}\n", "fix/login");
        assert_eq!(one, PullText { title: "Fix the login".into(), body: "It asked twice.\n\nCloses #3".into() });
        let more = pull_text("Add a test\u{1f}\u{1e}\nFix the login\u{1f}Body\u{1e}\n", "me/fix_login-page");
        assert_eq!(more, PullText { title: "Fix login page".into(), body: "- Add a test\n- Fix the login".into() });
        assert_eq!(pull_text("", "topic").title, "Topic");
    }

    #[test]
    fn the_description_is_read_from_the_input() {
        assert_eq!(pull_args("Fix it", "main", true), ["pr", "create", "--title", "Fix it", "--body-file", "-", "--base", "main", "--draft"]);
    }
}
