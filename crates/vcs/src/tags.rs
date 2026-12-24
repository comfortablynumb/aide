//! Tags: names for commits.

use serde::Serialize;

/// Lists the tags, the newest first.
pub const TAG_LIST: [&str; 3] = ["tag", "--sort=-creatordate", "--format=%(refname:short)%09%(creatordate:short)%09%(subject)"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub name: String,
    pub date: String,
    /// Its message, or that of the commit.
    pub subject: String,
}

pub fn parse_tags(text: &str) -> Vec<Tag> {
    let tag = |line: &str| {
        let mut fields = line.splitn(3, '\t').map(str::to_string);
        Some(Tag { name: fields.next().filter(|name| !name.is_empty())?, date: fields.next()?, subject: fields.next().unwrap_or_default() })
    };
    text.lines().filter_map(tag).collect()
}

/// What to do with a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagUse {
    /// Show the commits up to it.
    Show,
    /// Send it to the remote.
    Push,
    Delete,
    /// Delete it on the remote.
    DeleteRemote,
}

/// Names `commit`; with a message the tag tells who made it and when.
pub fn tag_args(name: &str, message: &str, commit: &str) -> Vec<String> {
    let about: &[&str] = if message.is_empty() { &[] } else { &["-a", "-m", message] };
    [&["tag"], about, &["--", name, commit]].concat().into_iter().map(str::to_string).collect()
}

/// The arguments to push or delete a tag; none for showing it.
pub fn tag_use_args(how: TagUse, name: &str, remote: &str) -> Vec<String> {
    let whole = format!("refs/tags/{name}");
    let args: &[&str] = match how {
        TagUse::Show => &[],
        TagUse::Push => &["push", remote, &whole],
        TagUse::Delete => &["tag", "-d", "--", name],
        TagUse::DeleteRemote => &["push", remote, "--delete", &whole],
    };
    args.iter().map(|arg| arg.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_listed_made_and_sent() {
        let tags = parse_tags("v1.1\t2026-02-03\tSecond\tone\nv1.0\t2026-01-02\t\n\n");
        assert_eq!(tags.iter().map(|tag| (tag.name.as_str(), tag.subject.as_str())).collect::<Vec<_>>(), [("v1.1", "Second\tone"), ("v1.0", "")]);
        assert_eq!(tag_args("v1", "", "abc").join(" "), "tag -- v1 abc");
        assert_eq!(tag_args("v1", "The first", "abc"), ["tag", "-a", "-m", "The first", "--", "v1", "abc"]);
        assert_eq!(tag_use_args(TagUse::Push, "v1", "origin").join(" "), "push origin refs/tags/v1");
        assert_eq!(tag_use_args(TagUse::DeleteRemote, "v1", "origin").join(" "), "push origin --delete refs/tags/v1");
        assert_eq!(tag_use_args(TagUse::Delete, "v1", "origin").join(" "), "tag -d -- v1");
    }
}
