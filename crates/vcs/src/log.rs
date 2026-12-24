use serde::Serialize;

/// `git log --pretty` format producing one tab-separated commit per line;
/// after the subject and a control character stand the names it has.
pub const LOG_FORMAT: &str = "--pretty=format:%h%x09%an%x09%ad%x09%s%x1f%D";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub tags: Vec<String>,
}

/// Parses the output of `git log` with [`LOG_FORMAT`].
pub fn parse_log(text: &str) -> Vec<Commit> {
    text.lines().filter_map(parse_commit).collect()
}

fn parse_commit(line: &str) -> Option<Commit> {
    let mut fields = line.splitn(4, '\t').map(str::to_string);
    let (hash, author, date, rest) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
    let (subject, names) = rest.split_once('\u{1f}').unwrap_or((&rest, ""));
    let tags = names.split(", ").filter_map(|name| name.strip_prefix("tag: ")).map(str::to_string).collect();
    Some(Commit { hash, author, date, subject: subject.to_string(), tags })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    pub remote: bool,
}

/// Parses `git branch -a`.
pub fn parse_branches(text: &str) -> Vec<Branch> {
    text.lines().filter(|line| !line.contains(" -> ") && line.len() > 2).map(parse_branch).collect()
}

fn parse_branch(line: &str) -> Branch {
    let name = line[2..].trim();
    let remote = name.strip_prefix("remotes/");
    Branch { name: remote.unwrap_or(name).to_string(), current: line.starts_with('*'), remote: remote.is_some() }
}

/// Who last changed a line.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct BlameLine {
    pub line: usize,
    pub hash: String,
    pub author: String,
    pub summary: String,
}

/// Parses `git blame --line-porcelain`.
pub fn parse_blame(text: &str) -> Vec<BlameLine> {
    let mut lines = Vec::new();
    let mut current = BlameLine::default();

    for line in text.lines() {
        if line.starts_with('\t') {
            lines.push(std::mem::take(&mut current));
            continue;
        }

        let (key, value) = line.split_once(' ').unwrap_or((line, ""));

        match key {
            "author" => current.author = value.to_string(),
            "summary" => current.summary = value.to_string(),
            hash if hash.len() == 40 && current.hash.is_empty() => {
                current.hash = hash[..8].to_string();
                current.line = value.split(' ').nth(1).and_then(|line| line.parse().ok()).unwrap_or(0);
            }
            _ => {}
        }
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_lines() {
        let commits = parse_log("a1b2c3d\tAda\t2026-01-02\tFix the\tparser\nbad line\n");
        assert_eq!(commits.len(), 1);
        assert_eq!((commits[0].hash.as_str(), commits[0].author.as_str(), commits[0].subject.as_str()), ("a1b2c3d", "Ada", "Fix the\tparser"));
    }

    #[test]
    fn a_commit_knows_its_tags() {
        let commits = parse_log("a1\tAda\t2026-01-02\tRelease\u{1f}HEAD -> main, tag: v1.0, tag: stable, origin/main\nb2\tAda\t2026-01-01\tFix\u{1f}\n");
        assert_eq!((commits[0].subject.as_str(), commits[0].tags.join(" "), commits[1].tags.len()), ("Release", "v1.0 stable".to_string(), 0));
    }

    #[test]
    fn parses_branches() {
        let branches = parse_branches("* main\n  feature/x\n  remotes/origin/HEAD -> origin/main\n  remotes/origin/main\n");
        let names: Vec<_> = branches.iter().map(|branch| (branch.name.as_str(), branch.current, branch.remote)).collect();
        assert_eq!(names, vec![("main", true, false), ("feature/x", false, false), ("origin/main", false, true)]);
    }

    #[test]
    fn parses_blame() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let text =
            format!("{hash} 1 1 1\nauthor Ada\nauthor-mail <a@b>\nsummary First\nfilename x\n\tline one\n{hash} 2 2\nauthor Bob\nsummary Second\n\tline two\n");
        let lines = parse_blame(&text);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].line, lines[0].hash.as_str(), lines[0].author.as_str(), lines[0].summary.as_str()), (1, "01234567", "Ada", "First"));
        assert_eq!((lines[1].line, lines[1].author.as_str()), (2, "Bob"));
    }
}
