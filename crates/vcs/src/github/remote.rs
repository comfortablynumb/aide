//! Which repository of GitHub a folder belongs to, and what a branch is
//! called there.

/// A repository on GitHub, as a remote names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub host: String,
    pub owner: String,
    pub name: String,
}

/// A remote of the folder that is on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub repository: Repository,
}

/// A branch of a remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBranch {
    pub remote: String,
    pub name: String,
    /// The commit it is at, when that was listed.
    pub commit: Option<String>,
}

/// What git knows about a branch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tracking {
    /// The commit of the branch itself.
    pub commit: String,
    /// The same branch on a remote; `None` when it was not pushed.
    pub pushed: Option<RemoteBranch>,
    /// The remote that `git push` uses for it, when one is set.
    pub push_remote: Option<String>,
    /// The main branch of each remote.
    trunks: Vec<(String, String)>,
}

const REMOTE_REFS: &str = "refs/remotes/";

impl Repository {
    /// How `gh` wants it named.
    pub fn slug(&self) -> String {
        format!("{}/{}/{}", self.host, self.owner, self.name)
    }

    /// Its page.
    pub fn url(&self) -> String {
        format!("https://{}", self.slug())
    }
}

impl RemoteBranch {
    /// The reference that git keeps of it.
    pub fn reference(&self) -> String {
        format!("{REMOTE_REFS}{}/{}", self.remote, self.name)
    }

    fn of(reference: &str) -> Option<Self> {
        let (remote, name) = reference.strip_prefix(REMOTE_REFS)?.split_once('/')?;
        Some(Self { remote: remote.to_string(), name: name.to_string(), commit: None })
    }
}

impl Tracking {
    /// The main branch of a remote, as it was when it was cloned.
    pub fn trunk_of(&self, remote: &str) -> Option<&str> {
        self.trunks.iter().find(|(name, _)| name == remote).map(|(_, branch)| branch.as_str())
    }

    fn is_trunk(&self, branch: &RemoteBranch) -> bool {
        self.trunk_of(&branch.remote).map_or(["main", "master"].contains(&branch.name.as_str()), |trunk| trunk == branch.name)
    }
}

/// The host that `gh` knows. Some name it in their SSH settings, to have
/// more than one key: `github-work`, `github.com-work`.
fn known_host(host: &str) -> String {
    let is_name = !host.contains('.') || host.starts_with("github.com-");

    if is_name { "github.com" } else { host }.to_string()
}

/// The repository behind the address of a remote, such as
/// `git@github.com:owner/name.git` or `https://github.com/owner/name`.
fn repository_of(address: &str) -> Option<Repository> {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.split_once('@').map_or(rest, |(_, rest)| rest);
    let (host, path) = rest.split_once([':', '/'])?;
    let is_port = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let path = path.split_once('/').filter(|(port, _)| is_port(port)).map_or(path, |(_, path)| path);
    let (owner, name) = path.trim_matches('/').split_once('/')?;
    let (host, name) = (host.to_lowercase(), name.trim_end_matches(".git"));
    let fits = host.contains("github") && !owner.is_empty() && !name.is_empty() && !name.contains('/');
    fits.then(|| Repository { host: known_host(&host), owner: owner.to_string(), name: name.to_string() })
}

/// The remotes listed by `git remote -v` that are on GitHub. Pull requests
/// go to the first one: `gh` too prefers the one a fork was made of.
pub fn github_remotes(listing: &str) -> Vec<Remote> {
    let mut remotes: Vec<Remote> = Vec::new();

    for line in listing.lines() {
        let mut parts = line.split_whitespace();

        if let Some((name, repository)) = parts.next().zip(parts.next().and_then(repository_of)) {
            if !remotes.iter().any(|remote| remote.name == name) {
                remotes.push(Remote { name: name.to_string(), repository });
            }
        }
    }

    remotes.sort_by_key(|remote| ["upstream", "github", "origin"].iter().position(|known| *known == remote.name).unwrap_or(3));
    remotes
}

/// Arguments of git that tell which remote the user named to `gh` as the
/// one that gets the pull requests (`gh repo set-default`).
pub const CHOSEN_REMOTE: [&str; 3] = ["config", "--get-regexp", r"^remote\..*\.gh-resolved$"];

/// Puts the remote first that is named in `settings`, the answer to
/// [`CHOSEN_REMOTE`].
pub fn put_chosen_first(remotes: &mut [Remote], settings: &str) {
    let name_of = |line: &str| line.trim().strip_suffix(".gh-resolved base")?.strip_prefix("remote.").map(str::to_string);
    let chosen = settings.lines().find_map(name_of);

    if let Some(index) = remotes.iter().position(|remote| Some(&remote.name) == chosen.as_ref()) {
        remotes[..=index].rotate_right(1);
    }
}

/// Arguments of git that tell all about a branch at once.
pub fn tracking_args(branch: &str) -> Vec<String> {
    let format = "--format=%(refname)%09%(objectname)%09%(symref)%09%(push:remotename)%09%(upstream)";
    let refs = [format!("refs/heads/{branch}"), format!("{REMOTE_REFS}*/{branch}"), format!("{REMOTE_REFS}*/HEAD")];
    ["for-each-ref".to_string(), format.to_string()].into_iter().chain(refs).collect()
}

/// Reads the answer to [`tracking_args`]. Git cannot always tell where it
/// pushes a branch to, so the branch of the same name on a remote counts
/// as it, and else the one it follows. A branch that follows the main one
/// was only made from that.
pub fn parse_tracking(text: &str, branch: &str) -> Tracking {
    let (mut tracking, mut twins, mut follows) = (Tracking::default(), Vec::new(), None);

    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [name, commit, target, push_remote, upstream] = fields[..] else {
            continue;
        };

        match (RemoteBranch::of(name), RemoteBranch::of(target)) {
            (None, _) => {
                tracking.commit = commit.to_string();
                tracking.push_remote = Some(push_remote.to_string()).filter(|remote| !remote.is_empty());
                follows = RemoteBranch::of(upstream);
            }
            (Some(_), Some(trunk)) => tracking.trunks.push((trunk.remote, trunk.name)),
            (Some(twin), None) if twin.name == branch => twins.push(RemoteBranch { commit: Some(commit.to_string()), ..twin }),
            _ => {}
        }
    }

    let preferred = |twin: &RemoteBranch| [tracking.push_remote.as_deref(), Some("origin")].iter().position(|remote| *remote == Some(&twin.remote));
    let twin = twins.into_iter().min_by_key(|twin| preferred(twin).unwrap_or(2));
    tracking.pushed = twin.or_else(|| follows.filter(|followed| !tracking.is_trunk(followed)));
    tracking
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(address: &str) -> String {
        repository_of(address).map_or_else(|| "none".to_string(), |found| found.slug())
    }

    #[test]
    fn remotes_name_a_repository_in_many_ways() {
        for address in [
            "git@github.com:me/app.git",
            "https://github.com/me/app",
            "https://me@github.com/me/app.git",
            "ssh://git@github.com:22/me/app.git",
            "git@github.com-work:me/app",
        ] {
            assert_eq!(shown(address), "github.com/me/app", "{address}");
        }

        assert_eq!(shown("https://github.company.com/team/app.git"), "github.company.com/team/app");
        assert_eq!(shown("git@github-work:me/my.app.git"), "github.com/me/my.app");
        assert_eq!([shown("git@gitlab.com:me/app.git"), shown("../other"), shown("/srv/github/app.git")], ["none", "none", "none"]);
    }

    #[test]
    fn pull_requests_of_a_fork_go_to_the_repository_it_was_made_of() {
        let listing = "origin\tgit@github.com:me/app.git (fetch)\norigin\tgit@github.com:me/app.git (push)\nupstream\thttps://github.com/team/app (fetch)\n";
        let remotes: Vec<String> = github_remotes(listing).iter().map(|remote| format!("{} {}", remote.name, remote.repository.owner)).collect();
        assert_eq!(remotes, ["upstream team", "origin me"]);
        let remotes = github_remotes("backup\t/srv/app.git (fetch)\nhub\tgit@github.com:me/app.git (fetch)\n");
        assert_eq!((remotes.len(), remotes[0].repository.url().as_str()), (1, "https://github.com/me/app"));
        assert!(github_remotes("origin\tgit@gitlab.com:me/app.git (fetch)\n").is_empty());
    }

    #[test]
    fn the_remote_the_user_chose_goes_first() {
        let listing = "origin\tgit@github.com:me/app.git (fetch)\nupstream\thttps://github.com/team/app (fetch)\n";
        let first = |settings: &str| {
            let mut remotes = github_remotes(listing);
            put_chosen_first(&mut remotes, settings);
            remotes.iter().map(|remote| remote.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(first("remote.origin.gh-resolved base\n"), ["origin", "upstream"]);
        assert_eq!([first(""), first("remote.gone.gh-resolved base\n")], [["upstream", "origin"], ["upstream", "origin"]]);
    }

    const TRUNK: &str = "refs/remotes/origin/HEAD\tc0\trefs/remotes/origin/main\t\t\n";

    /// Where a branch is, for the lines git lists.
    fn place(lines: &str, branch: &str) -> String {
        let pushed = parse_tracking(&format!("{lines}{TRUNK}"), branch).pushed;
        pushed.map_or_else(|| "nowhere".to_string(), |pushed| format!("{} {:?}", pushed.reference(), pushed.commit))
    }

    #[test]
    fn a_branch_is_found_on_the_remote_it_was_pushed_to() {
        let upstream = "refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/topic\nrefs/remotes/origin/topic\tc2\t\t\t\n";
        assert_eq!(place(upstream, "topic"), "refs/remotes/origin/topic Some(\"c2\")");
        // Follows the original, and was pushed to the fork.
        let fork = "refs/heads/topic\tc1\t\tupstream\trefs/remotes/upstream/main\nrefs/remotes/origin/topic\tc2\t\t\t\n";
        assert_eq!(place(fork, "topic"), "refs/remotes/origin/topic Some(\"c2\")");
        let both = "refs/heads/main\tc1\t\tupstream\trefs/remotes/upstream/main\nrefs/remotes/origin/main\tc2\t\t\t\nrefs/remotes/upstream/main\tc3\t\t\t\n";
        assert_eq!(place(both, "main"), "refs/remotes/upstream/main Some(\"c3\")");
        let renamed = "refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/me/topic\n";
        assert_eq!(place(renamed, "topic"), "refs/remotes/origin/me/topic None");
    }

    #[test]
    fn a_branch_made_from_the_main_one_is_not_pushed_yet() {
        assert_eq!(place("refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/main\n", "topic"), "nowhere");
        assert_eq!(place("refs/heads/topic\tc1\t\t\t\n", "topic"), "nowhere");
        let tracking = parse_tracking(&format!("refs/heads/topic\tc1\t\torigin\trefs/remotes/origin/main\n{TRUNK}"), "topic");
        assert_eq!((tracking.commit.as_str(), tracking.push_remote.as_deref(), tracking.trunk_of("origin")), ("c1", Some("origin"), Some("main")));
        assert_eq!(tracking.trunk_of("upstream"), None);
        assert_eq!(tracking_args("fix/login")[2..], ["refs/heads/fix/login", "refs/remotes/*/fix/login", "refs/remotes/*/HEAD"]);
    }
}
