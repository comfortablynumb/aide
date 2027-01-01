//! Searching the text of many files: several threads read and match the
//! files, in batches that grow, so that a search with few results ends
//! early and one over a large project uses every core. The matches come
//! back in the order of the files, whatever thread found them.

use crate::find::{matches_in, Found};
use crate::lsp::Usage;
use aide_workspace::FileSystem;
use regex::Regex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const MAX_FILE_BYTES: usize = 2 << 20;
/// Reading is what takes the time when the files are not in the system's
/// cache, and threads that wait for the disk cost nothing: more of them
/// than cores are used.
const MAX_WORKERS: usize = 32;
const FIRST_BATCH: usize = 64;
const LARGEST_BATCH: usize = 4096;

/// A file to search: its path and, for open files, the editor's text.
pub(crate) struct Candidate {
    pub path: String,
    pub text: Option<String>,
}

/// Which files of a project a search covers. Made on the UI thread from
/// what is cheap to take there; the list of files is drawn up by the
/// search's own thread, so that starting a search in a project of a
/// hundred thousand files does not hold up the window.
pub(crate) struct Scope {
    pub paths: std::sync::Arc<aide_workspace::Paths>,
    pub root: String,
    /// Only files below this folder (it ends with `/`).
    pub folder: Option<String>,
    pub mask: aide_workspace::FileMask,
    /// The text of the files that are open, as edited.
    pub open: std::collections::HashMap<String, String>,
}

impl Scope {
    /// The files to search, in the order of the index.
    pub fn candidates(self) -> Vec<Candidate> {
        self.candidates_where(|_| true)
    }

    /// Those of them that `fits` says.
    pub fn candidates_where(mut self, fits: impl Fn(&str) -> bool) -> Vec<Candidate> {
        let (folder, mask, root) = (self.folder.take(), &self.mask, &self.root);
        let wanted =
            |path: &&str| folder.as_ref().is_none_or(|folder| path.starts_with(folder.as_str())) && mask.matches(aide_workspace::relative_to(path, root));
        let paths: Vec<&str> = self.paths.files().filter(wanted).filter(|path| fits(path)).collect();
        paths.into_iter().map(|path| Candidate { path: path.to_string(), text: self.open.remove(path) }).collect()
    }
}

/// What every file is searched for.
pub(crate) struct Wanted<'a> {
    pub pattern: &'a Regex,
    /// True when a match inside a line is also a match in the whole
    /// text, so that most files are ruled out with one fast scan.
    pub prefilter: bool,
    /// Matches to return at most.
    pub limit: usize,
    /// Set when nobody waits for the result any more (a newer search
    /// began, or the caller gave up): the search ends at the next file.
    pub stop: &'a AtomicBool,
}

struct Batch<'a> {
    files: &'a [Candidate],
    next: AtomicUsize,
    wanted: &'a Wanted<'a>,
    fs: &'a dyn FileSystem,
}

impl Batch<'_> {
    /// Takes files until none is left; returns the matches per file.
    fn work(&self) -> Vec<(usize, Vec<Usage>)> {
        let mut found = Vec::new();

        loop {
            let index = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(candidate) = self.files.get(index).filter(|_| !self.wanted.stop.load(Ordering::Relaxed)) else {
                return found;
            };
            let hits = self.search(candidate);

            if !hits.is_empty() {
                found.push((index, hits));
            }
        }
    }

    fn search(&self, candidate: &Candidate) -> Vec<Usage> {
        let read;
        let text = match &candidate.text {
            Some(text) => text.as_str(),
            None => {
                read = self.read(&candidate.path);
                read.as_str()
            }
        };
        let ruled_out = self.wanted.prefilter && !self.wanted.pattern.is_match(text);

        if ruled_out || text.contains('\0') {
            return Vec::new();
        }

        matches_in(&candidate.path, text, self.wanted.pattern, self.wanted.limit + 1)
    }

    /// The text of a file, read once; empty for what is not searched:
    /// very large files and files that are not text.
    fn read(&self, path: &str) -> String {
        let bytes = self.fs.read(path).unwrap_or_default();

        match bytes.len() > MAX_FILE_BYTES || aide_workspace::is_binary(&bytes) {
            true => String::new(),
            false => aide_workspace::decode(bytes).0,
        }
    }

    /// Searches the batch on `workers` threads; matches in file order.
    fn run(&self, workers: usize) -> Vec<Usage> {
        let mut found = match workers {
            0 | 1 => self.work(),
            _ => std::thread::scope(|scope| {
                let threads: Vec<_> = (0..workers).map(|_| scope.spawn(|| self.work())).collect();
                threads.into_iter().flat_map(|thread| thread.join().unwrap_or_default()).collect()
            }),
        };
        found.sort_by_key(|(index, _)| *index);
        found.into_iter().flat_map(|(_, hits)| hits).collect()
    }
}

fn worker_count(files: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    (cores * 2).min(MAX_WORKERS).min(files / 8).max(1)
}

/// Searches `candidates` in order and stops once `limit` is passed.
pub(crate) fn search_files(candidates: &[Candidate], wanted: &Wanted, fs: &dyn FileSystem) -> Found {
    let mut found = Found::default();
    let (mut rest, mut size) = (candidates, FIRST_BATCH);

    while !rest.is_empty() && found.matches.len() <= wanted.limit && !wanted.stop.load(Ordering::Relaxed) {
        let (files, later) = rest.split_at(size.min(rest.len()));
        let batch = Batch { files, next: AtomicUsize::new(0), wanted, fs };
        found.matches.extend(batch.run(worker_count(files.len())));
        (rest, size) = (later, (size * 2).min(LARGEST_BATCH));
    }

    found.truncated = found.matches.len() > wanted.limit;
    found.matches.truncate(wanted.limit);
    found.files = files_of(&found.matches);
    found
}

/// How many files the matches are in; they come grouped by file.
fn files_of(matches: &[Usage]) -> usize {
    let mut files = usize::from(!matches.is_empty());

    for pair in matches.windows(2) {
        files += usize::from(pair[0].location.path != pair[1].location.path);
    }

    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find::Query;
    use aide_workspace::MemoryFs;

    fn candidates(count: usize) -> (MemoryFs, Vec<Candidate>) {
        let mut fs = MemoryFs::new();
        let mut files = Vec::new();

        for index in 0..count {
            let path = format!("/p/f{index:04}.txt");
            let text = if index % 3 == 0 { format!("alpha {index}\nneedle here\n") } else { "nothing\n".to_string() };
            fs = fs.with_file(&path, &text);
            files.push(Candidate { path, text: None });
        }

        (fs, files)
    }

    fn search(files: &[Candidate], fs: &MemoryFs, limit: usize) -> Found {
        let query = Query::plain("needle");
        let pattern = query.compile().unwrap();
        search_files(files, &Wanted { pattern: &pattern, prefilter: query.line_independent(), limit, stop: &AtomicBool::new(false) }, fs)
    }

    #[test]
    fn finds_every_match_in_file_order_across_threads() {
        let (fs, files) = candidates(900);
        let found = search(&files, &fs, 10_000);
        assert_eq!((found.matches.len(), found.files, found.truncated), (300, 300, false));
        let paths: Vec<&str> = found.matches.iter().map(|usage| usage.location.path.as_str()).collect();
        assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(found.matches[1].location.line, 2);
    }

    #[test]
    fn a_stopped_search_reads_nothing_more() {
        let (fs, files) = candidates(900);
        let query = Query::plain("needle");
        let pattern = query.compile().unwrap();
        let stop = AtomicBool::new(true);
        let found = search_files(&files, &Wanted { pattern: &pattern, prefilter: true, limit: 10_000, stop: &stop }, &fs);
        assert!(found.matches.is_empty());
    }

    #[test]
    fn stops_at_the_limit_with_the_first_matches() {
        let (fs, files) = candidates(900);
        let found = search(&files, &fs, 5);
        assert!(found.truncated);
        let paths: Vec<&str> = found.matches.iter().map(|usage| usage.location.path.as_str()).collect();
        assert_eq!(paths, ["/p/f0000.txt", "/p/f0003.txt", "/p/f0006.txt", "/p/f0009.txt", "/p/f0012.txt"]);
    }

    #[test]
    fn open_files_are_searched_as_edited_and_binaries_skipped() {
        let fs = MemoryFs::new().with_file("/p/a.txt", "old text").with_file("/p/b.bin", "needle\0binary");
        let files = [Candidate { path: "/p/a.txt".into(), text: Some("a needle typed".into()) }, Candidate { path: "/p/b.bin".into(), text: None }];
        let found = search(&files, &fs, 10);
        assert_eq!(found.matches.len(), 1);
        assert_eq!(found.matches[0].location.column, 3);
    }
}
