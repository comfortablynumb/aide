//! Tags: naming a commit, sending the name to the remote, deleting it.

use super::{GitPick, LogOf};
use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use aide_vcs::{parse_tags, tag_args, tag_use_args, Tag, TagUse, TAG_LIST};

/// What the prompts for a tag are about.
#[derive(Debug, Default)]
pub struct TagPrompt {
    /// The commit that gets a name.
    commit: Option<String>,
    /// The tag that is to be deleted, and where.
    deleting: Option<(TagUse, String)>,
}

/// A name, and the message after it.
fn name_and_message(text: &str) -> (&str, &str) {
    let text = text.trim();
    text.split_once(char::is_whitespace).map_or((text, ""), |(name, message)| (name, message.trim()))
}

impl Ide {
    pub fn tags(&self) -> Result<Vec<Tag>, String> {
        self.git(&TAG_LIST.map(str::to_string)).map(|listed| parse_tags(&listed))
    }

    pub(super) fn tag_items(&self, how: TagUse) -> Result<Vec<PopupItem>, String> {
        let item = |tag: Tag| PopupItem {
            detail: format!("{}  {}", tag.date, tag.subject),
            action: PopupAction::Git(GitPick::Tag(how), tag.name.clone()),
            label: tag.name,
        };
        self.tags().map(|tags| tags.into_iter().map(item).collect())
    }

    /// Asks for the name of a tag at a commit.
    pub fn ask_tag_at(&mut self, commit: Option<String>) -> Result<(), String> {
        self.vcs.ui.tag.commit = Some(self.commit_of(commit)?);
        self.open_git_popup(PopupMode::NewTag);
        Ok(())
    }

    pub(crate) fn finish_tag(&mut self, text: &str) -> Result<(), String> {
        let commit = self.vcs.ui.tag.commit.take().ok_or("no commit was chosen")?;
        let (name, message) = name_and_message(text);
        self.create_tag(name, message, &commit)
    }

    pub fn create_tag(&mut self, name: &str, message: &str, commit: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("a tag needs a name".to_string());
        }

        self.git_change(&tag_args(name, message, commit))?;
        self.set_status(format!("Tagged {commit} as {name}; Push Tag sends it to the remote"));
        self.reload_tags();
        Ok(())
    }

    fn reload_tags(&mut self) {
        if self.vcs.ui.log.read {
            self.load_git_log();
        }
    }

    /// The remote the branch follows, or the only one there is.
    fn remote(&self) -> Result<String, String> {
        let upstream = self.vcs.status.upstream.as_ref().and_then(|upstream| upstream.split_once('/')).map(|(remote, _)| remote.to_string());
        let listed = || self.git(&["remote".to_string()]).ok()?.lines().next().map(str::to_string);
        upstream.or_else(listed).ok_or_else(|| "this repository has no remote".to_string())
    }

    /// What was chosen from the list of tags; deleting one is asked for
    /// again.
    pub(super) fn choose_tag(&mut self, how: TagUse, name: &str) -> Result<(), String> {
        match how {
            TagUse::Show => {
                self.show_log_of(LogOf::Branch(name.to_string()));
                Ok(())
            }
            TagUse::Push => self.use_tag(how, name),
            TagUse::Delete | TagUse::DeleteRemote => {
                self.vcs.ui.tag.deleting = Some((how, name.to_string()));
                self.open_git_popup(PopupMode::DeleteTag);
                self.set_status(match how {
                    TagUse::Delete => format!("Delete the tag {name} here?"),
                    _ => format!("Delete the tag {name} on the remote, for everybody?"),
                });
                Ok(())
            }
        }
    }

    pub(crate) fn finish_delete_tag(&mut self) -> Result<(), String> {
        let (how, name) = self.vcs.ui.tag.deleting.take().ok_or("no tag was chosen")?;
        self.use_tag(how, &name)
    }

    /// Pushes or deletes a tag in the background.
    pub fn use_tag(&mut self, how: TagUse, name: &str) -> Result<(), String> {
        let remote = if how == TagUse::Delete { String::new() } else { self.remote()? };
        let title = match how {
            TagUse::Show => return self.choose_tag(how, name),
            TagUse::Push => format!("Push tag {name} to {remote}"),
            TagUse::Delete => format!("Delete tag {name}"),
            TagUse::DeleteRemote => format!("Delete tag {name} on {remote}"),
        };
        self.start_git(&title, tag_use_args(how, name, &remote))
    }
}

#[cfg(test)]
mod tests {
    use super::super::operation::test_support::{ide, ran};
    use super::*;
    use aide_process::MockRun;

    #[test]
    fn a_commit_gets_a_tag_that_is_pushed_and_deleted() {
        let rules = [
            ("git status", MockRun::ok("## main...upstream/main\n")),
            ("git tag --sort", MockRun::ok("v1.0\t2026-01-02\tFirst\n")),
            ("git tag", MockRun::ok("")),
            ("git push", MockRun::ok(" * [new tag] v1.0 -> v1.0\n")),
        ];
        let (mut ide, git) = ide(&rules, &[]);
        ide.ask_tag_at(Some("abc".into())).unwrap();
        assert!(ide.finish_tag("  ").is_err());
        ide.ask_tag_at(Some("abc".into())).unwrap();
        ide.finish_tag(" v1.0  The first one ").unwrap();
        assert!(ran(&git, "git tag -a -m \"The first one\" -- v1.0 abc"), "{:?}", git.displayed_runs());
        ide.open_git_pick(GitPick::Tag(TagUse::Push)).unwrap();
        assert_eq!(ide.popup.as_ref().unwrap().items[0].detail, "2026-01-02  First");
        ide.choose_popup_item();
        ide.tick();
        assert!(ran(&git, "git push upstream refs/tags/v1.0"), "the remote of the branch");
        ide.open_git_pick(GitPick::Tag(TagUse::Delete)).unwrap();
        ide.choose_popup_item();
        assert_eq!(ide.popup.as_ref().map(|popup| popup.mode), Some(PopupMode::DeleteTag), "it asks first");
        assert!(!ran(&git, "git tag -d -- v1.0"));
        ide.finish_delete_tag().unwrap();
        ide.tick();
        assert!(ran(&git, "git tag -d -- v1.0"));
    }
}
