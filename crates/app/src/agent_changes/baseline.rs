//! What the files were like before the agent changed them, kept as an
//! index of git beside the repository's own. Git compares, stores and
//! restores the files, so nothing of them stays in memory, and the next
//! commit is not touched.

use aide_process::{CommandSpec, ProcessHost};
use aide_vcs::{FileState, Merge3, StatusEntry};
use aide_workspace::FileSystem;
use std::collections::{BTreeMap, BTreeSet};

/// Name of the index in the folder of the repository.
const INDEX: &str = "aide-review-index";
/// Files git does not know are only kept up to this size: they would all
/// be stored a second time.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Where a baseline is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// Top folder of the repository.
    pub root: String,
    /// The index with the baseline.
    pub index: String,
    /// Files that were there but too large to keep.
    pub skipped: BTreeSet<String>,
}

/// A file the user changed since the last look, as it was before that;
/// `None` when it was not there.
pub(crate) type UserChanges = BTreeMap<String, Option<String>>;

/// What happened besides the agent's work since the last look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Aside {
    pub edited: UserChanges,
    /// Files and folders the user moved, copied or deleted.
    pub moved: BTreeSet<String>,
    /// Git changed files for the user (a merge, a commit, a checkout):
    /// the files listed before that. The others are not the agent's work,
    /// and neither is what is in the last commit now.
    pub git: Option<BTreeSet<String>>,
}

/// Does the work; borrowed by the background.
pub(crate) struct Baseline<'a> {
    pub processes: &'a dyn ProcessHost,
    pub fs: &'a dyn FileSystem,
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

/// The parts of an output that git ends with a zero each.
fn parts(output: &str) -> impl Iterator<Item = &str> {
    output.split('\0').filter(|part| !part.is_empty())
}

/// Reads `git diff --name-status -z`.
fn parse_states(output: &str) -> Vec<StatusEntry> {
    let fields: Vec<&str> = parts(output).collect();
    let state = |code: &str| match code.chars().next() {
        Some('A') => FileState::Added,
        Some('D') => FileState::Deleted,
        _ => FileState::Modified,
    };
    fields.as_chunks::<2>().0.iter().map(|[code, path]| entry(path, state(code))).collect()
}

fn entry(path: &str, state: FileState) -> StatusEntry {
    StatusEntry { path: path.to_string(), staged: FileState::Unchanged, unstaged: state, renamed_from: None }
}

/// A text with plain line ends, with those that `like` has.
fn with_ends_of(like: &str, text: String) -> String {
    if like.contains("\r\n") {
        text.replace('\n', "\r\n")
    } else {
        text
    }
}

impl Baseline<'_> {
    fn run(&self, cwd: &str, args: Vec<String>, (index, input): (Option<&str>, Option<String>)) -> Result<String, String> {
        let mut spec = CommandSpec::new("git").args(args).cwd(cwd);
        // Looking must not get in the way of a write to the same index.
        spec.env.push(("GIT_OPTIONAL_LOCKS".to_string(), "0".to_string()));
        spec.env.extend(index.map(|index| ("GIT_INDEX_FILE".to_string(), index.to_string())));
        spec.input = input.map(String::into_bytes);
        let captured = self.processes.capture(&spec).map_err(|error| error.to_string())?;

        match captured.success() {
            true => Ok(captured.stdout),
            false => Err(captured.stderr.trim().to_string()),
        }
    }

    /// Runs git with the baseline in place of the index.
    pub fn git(&self, place: &Place, args: &[&str], input: Option<String>) -> Result<String, String> {
        self.run(&place.root, words(args), (Some(&place.index), input))
    }

    fn repository_of(&self, folder: &str) -> Result<(Place, String), String> {
        let folders = self.run(folder, words(&["rev-parse", "--show-toplevel", "--absolute-git-dir"]), (None, None))?;
        let mut folders = folders.lines().map(|folder| aide_workspace::normalize_path(folder.trim()));
        let (root, git_dir) = folders.next().zip(folders.next()).ok_or("this folder is not in a git repository")?;
        Ok((Place { root, index: format!("{git_dir}/{INDEX}"), skipped: BTreeSet::new() }, format!("{git_dir}/index")))
    }

    /// Files that neither the baseline nor `.gitignore` names.
    fn unknown(&self, place: &Place) -> Result<Vec<String>, String> {
        let listed = self.git(place, &["ls-files", "-z", "--others", "--exclude-standard"], None)?;
        Ok(parts(&listed).map(str::to_string).collect())
    }

    /// Makes the files as they are now the baseline.
    pub fn take(&self, folder: &str) -> Result<Place, String> {
        let (mut place, own_index) = self.repository_of(folder)?;
        // The repository's index knows which files are unchanged, which
        // spares git from reading all of them.
        let copied = self.fs.read(&own_index).ok().map(|bytes| self.fs.write(&place.index, &bytes));

        if !matches!(copied, Some(Ok(()))) {
            let _ = self.fs.remove(&place.index);
        }

        self.git(&place, &["add", "-u"], None)?;
        let too_large = |path: &String| self.fs.stat(&format!("{}/{path}", place.root)).is_ok_and(|stat| stat.len > MAX_BYTES);
        let (large, small): (Vec<String>, Vec<String>) = self.unknown(&place)?.into_iter().partition(too_large);
        self.keep(&place, &small)?;
        place.skipped = large.into_iter().collect();
        Ok(place)
    }

    /// Takes the files as they are now into the baseline.
    pub fn keep(&self, place: &Place, paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }

        let list = paths.iter().map(|path| format!("{path}\0")).collect::<String>();
        self.git(place, &["update-index", "--add", "--remove", "-z", "--stdin"], Some(list)).map(|_| ())
    }

    /// The text of a file in the baseline; an error when it is not there.
    pub fn text(&self, place: &Place, path: &str) -> Result<String, String> {
        self.git(place, &["show", "--no-color", &format!(":{path}")], None)
    }

    /// Gives a file of the baseline another text.
    pub fn set_text(&self, place: &Place, path: &str, text: String) -> Result<(), String> {
        let listed = self.git(place, &["ls-files", "--stage", "--", path], None)?;
        let mode = listed.split(' ').next().filter(|mode| !mode.is_empty()).unwrap_or("100644").to_string();
        let id = self.git(place, &["hash-object", "-w", "--stdin"], Some(text))?;
        self.git(place, &["update-index", "--add", "--cacheinfo", &format!("{mode},{},{path}", id.trim())], None).map(|_| ())
    }

    /// Puts what the user did to a file into the baseline, so that only
    /// the agent's work differs from it. Where both changed the same
    /// lines, the change stays listed.
    fn absorb_edit(&self, place: &Place, path: &str, before: Option<&str>) -> Result<(), String> {
        let after = self.fs.read(&format!("{}/{path}", place.root)).ok().and_then(|bytes| String::from_utf8(bytes).ok());

        match (self.text(place, path), before, after) {
            (Err(_), None, Some(_)) | (Ok(_), _, None) => self.keep(place, &[path.to_string()]),
            (Ok(baseline), Some(before), Some(after)) => {
                let merged = Merge3::new(before, &baseline, &after);

                match merged.open() {
                    0 => self.set_text(place, path, with_ends_of(&baseline, merged.text(("", "")))),
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    /// The files whose text is that of the last commit.
    fn committed(&self, place: &Place, listed: &[StatusEntry]) -> Result<Vec<String>, String> {
        let differ = self.run(&place.root, words(&["diff", "--name-only", "-z", "--no-renames", "HEAD"]), (None, None))?;
        let fresh = self.run(&place.root, words(&["ls-files", "-z", "--others", "--exclude-standard"]), (None, None))?;
        let open: BTreeSet<&str> = parts(&differ).chain(parts(&fresh)).collect();
        Ok(listed.iter().filter(|entry| !open.contains(entry.path.as_str())).map(|entry| entry.path.clone()).collect())
    }

    fn differing(&self, place: &Place) -> Result<Vec<StatusEntry>, String> {
        let mut found = parse_states(&self.git(place, &["diff", "--name-status", "-z", "--no-renames", "--no-ext-diff"], None)?);
        found.extend(self.unknown(place)?.iter().filter(|path| !place.skipped.contains(*path)).map(|path| entry(path, FileState::Added)));
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }

    /// The files the agent changed, after `aside` was taken in.
    pub fn changes(&self, place: &Place, aside: &Aside) -> Result<Vec<StatusEntry>, String> {
        for (path, before) in &aside.edited {
            self.absorb_edit(place, path, before.as_deref())?;
        }

        let found = self.differing(place)?;
        let below = |path: &str| aside.moved.iter().any(|moved| path == moved || path.strip_prefix(moved.as_str()).is_some_and(|rest| rest.starts_with('/')));
        let mut done: Vec<String> = found.iter().map(|entry| entry.path.clone()).filter(|path| below(path)).collect();

        if let Some(listed) = &aside.git {
            done.extend(found.iter().map(|entry| entry.path.clone()).filter(|path| !listed.contains(path)));
            done.extend(self.committed(place, &found)?);
        }

        self.keep(place, &done)?;
        Ok(found.into_iter().filter(|entry| !done.contains(&entry.path)).collect())
    }

    /// Whether a file has plain line ends where git would write others.
    fn has_plain_ends(&self, place: &Place, path: &str) -> bool {
        self.fs.read(&format!("{}/{path}", place.root)).is_ok_and(|bytes| bytes.contains(&b'\n') && !bytes.windows(2).any(|pair| pair == b"\r\n"))
    }

    /// Writes the files as they are in the baseline, with the line ends
    /// they have on disk.
    pub fn restore(&self, place: &Place, paths: &[String]) -> Result<(), String> {
        const PLAIN: [&str; 4] = ["-c", "core.autocrlf=false", "-c", "core.eol=lf"];
        let (plain, others): (Vec<&String>, Vec<&String>) = paths.iter().partition(|path| self.has_plain_ends(place, path));

        for (options, group) in [(&PLAIN[..], plain), (&[], others)] {
            if !group.is_empty() {
                let list = group.iter().map(|path| format!("{path}\0")).collect::<String>();
                self.git(place, &[options, &["checkout-index", "-f", "-z", "--stdin"]].concat(), Some(list))?;
            }
        }

        Ok(())
    }
}
