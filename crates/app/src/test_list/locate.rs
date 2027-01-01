//! Where a test is: the line on which it failed, which its output names,
//! or its function, which is looked for among the files of the project.

use crate::find_files::{search_files, Scope, Wanted};
use crate::ide::{Focus, Ide};
use crate::run::{resolve_tool_path, Location, Message};
use crate::util::truncate;
use aide_runner::{TestOutcome, TestResult, TestSearch, TestTool};
use aide_workspace::{file_name_of, is_inside, relative_to, FileSystem};
use regex::Regex;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

/// Places with the name of a test that are compared.
const MOST_PLACES: usize = 2000;
const LONGEST_NAME: usize = 60;
/// Files that tell which package a test is in.
const MANIFESTS: [&str; 2] = ["Cargo.toml", "go.mod"];

/// What is done with the place of a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Show {
    /// It is shown, and the list keeps the keyboard.
    Look,
    /// The editor gets the keyboard.
    Open,
}

/// The end of a search for a test.
pub(crate) struct FoundTest {
    /// The number of the search; only the last one counts.
    pub number: u64,
    pub place: Result<Location, String>,
    pub show: Show,
}

/// The search for the function of a test, on a thread of its own.
struct Hunt {
    test: TestResult,
    scope: Scope,
    manifests: Vec<String>,
    /// The folder the run started in.
    cwd: String,
}

impl Hunt {
    fn place(mut self, fs: &dyn FileSystem) -> Option<Location> {
        let read = |path: String| fs.read_to_string(&path).ok().map(|text| (path, text));
        let manifests: Vec<(String, String)> = std::mem::take(&mut self.manifests).into_iter().filter_map(read).collect();
        let folder = self.test.package_folder(&manifests);

        if let Some((path, line)) = self.test.own_place() {
            let folders = folder.iter().chain([&self.cwd]);
            let found = folders.map(|folder| resolve_tool_path(folder, &path)).find(|path| fs.is_file(path));
            return found.map(|path| Location { path, line, column: 1 });
        }

        let search = self.test.search();
        // First in its own package.
        let inside = folder.map(|folder| format!("{folder}/")).filter(|folder| folder.len() > self.scope.root.len() + 1);
        inside.and_then(|folder| self.function(&search, Some(folder), fs)).or_else(|| self.function(&search, None, fs))
    }

    /// The place in `folder`, or in the whole project, that fits best.
    fn function(&mut self, search: &TestSearch, folder: Option<String>, fs: &dyn FileSystem) -> Option<Location> {
        let patterns: Vec<Regex> = search.patterns.iter().filter_map(|pattern| Regex::new(pattern).ok()).collect();
        let any = search.patterns.iter().map(|pattern| format!("(?:{pattern})")).collect::<Vec<_>>().join("|");
        let pattern = Regex::new(&format!("(?m){any}")).ok()?;
        let scope = Scope { paths: self.scope.paths.clone(), root: self.scope.root.clone(), folder, mask: Default::default(), open: self.scope.open.clone() };
        let candidates = scope.candidates_where(|path| search.covers(path));
        let wanted = Wanted { pattern: &pattern, prefilter: true, limit: MOST_PLACES, stop: &AtomicBool::new(false) };
        let found = search_files(&candidates, &wanted, fs).matches;
        let rank = |place: &crate::lsp::Usage| {
            let pattern = patterns.iter().position(|pattern| pattern.is_match(&place.text)).unwrap_or(patterns.len());
            search.rank(relative_to(&place.location.path, &self.scope.root), pattern)
        };
        // Of equal ones the first counts.
        let best = found.into_iter().rev().max_by_key(rank)?;
        Some(best.location)
    }
}

impl Ide {
    /// Opens the line where the selected test failed, or its function.
    pub(crate) fn open_selected_test(&mut self, show: Show) {
        if let Some(at) = self.selected_test() {
            self.open_test(at, show);
        }
    }

    pub(crate) fn open_test(&mut self, at: usize, show: Show) {
        match self.failure_place(at) {
            Some(place) => self.show_test(Ok(place), show),
            None => {
                let started = self.find_test(at, show).map(|_| ());
                self.status_of(started);
            }
        }
    }

    /// The line of the project on which a test failed, as its output says.
    pub(crate) fn failure_place(&self, at: usize) -> Option<Location> {
        let test = self.run.tests.get(at).filter(|test| test.outcome == TestOutcome::Failed)?;
        let index = &self.workspace.as_ref()?.index;
        let own = |path: &str| is_inside(path, index.root()) && index.files().any(|file| file == path);
        let lines = &self.run.output[self.test_output(at)?];
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        let found = test.failure_line(&texts, |at| lines[at].location.as_ref().is_some_and(|place| own(&place.path)))?;
        lines[found].location.clone()
    }

    /// Looks for the function of a test. Returns the number of the search,
    /// which [`FoundTest`] has too.
    pub(crate) fn find_test(&mut self, at: usize, show: Show) -> Result<u64, String> {
        let test = self.run.tests.get(at).cloned().ok_or("no test is selected")?;
        let workspace = self.workspace.as_ref().ok_or("no folder is open")?;
        let (paths, root) = (workspace.index.snapshot(), workspace.root.clone());
        let manifests = match test.tool {
            TestTool::Cargo | TestTool::Go | TestTool::File => {
                paths.files().filter(|path| MANIFESTS.contains(&file_name_of(path))).map(str::to_string).collect()
            }
            _ => Vec::new(),
        };
        let scope = Scope { paths, root, folder: None, mask: Default::default(), open: self.open_texts() };
        let hunt = Hunt { test, scope, manifests, cwd: self.run.cwd.clone() };
        self.run.searches += 1;
        let (number, fs) = (self.run.searches, self.services.fs.clone());
        let (outbox, waker) = (self.run.outbox.clone(), self.waker.clone());

        self.services.background.spawn(Box::new(move || {
            let name = truncate(&hunt.test.name, LONGEST_NAME);
            let place = hunt.place(fs.as_ref()).ok_or_else(|| format!("The function of `{name}` was not found in this project"));
            let _ = outbox.send(Message::TestFound(FoundTest { number, place, show }));
            waker();
        }));
        Ok(number)
    }

    /// A search has ended.
    pub(crate) fn test_found(&mut self, found: FoundTest) {
        if found.number == self.run.searches {
            self.run.found = Some((found.number, found.place.clone()));
            self.show_test(found.place, found.show);
        }
    }

    fn show_test(&mut self, place: Result<Location, String>, show: Show) {
        let focus = self.focus.clone();
        let done = place.and_then(|place| match show {
            Show::Open => self.open_location(&place).map_err(|error| error.to_string()),
            Show::Look => self.show_place(&place).map_err(|error| error.to_string()),
        });

        if show == Show::Look && focus != Focus::Editor {
            self.focus = focus;
        }

        self.status_of(done);
        self.request_redraw();
    }

    /// Go names the files of a test without their folder. Its package,
    /// which is named last, tells it: the lines before are corrected.
    pub(crate) fn place_in_package(&mut self, package: &str) {
        let end = self.run.output.len().saturating_sub(1);
        let first = self.run.output[..end].iter().rposition(|line| aide_runner::go_package(&line.text).is_some()).map_or(0, |at| at + 1);
        let mut known: HashMap<String, Option<String>> = HashMap::new();

        for at in first..end {
            let line = &self.run.output[at];
            let Some(wrong) = line.location.clone().filter(|place| is_bare(&line.text, file_name_of(&place.path))) else {
                continue;
            };
            let right = known.entry(wrong.path.clone()).or_insert_with_key(|path| self.in_package(package, file_name_of(path)));

            if let Some(path) = right.clone().filter(|path| *path != wrong.path) {
                let same = |problem: &&mut aide_runner::Problem| problem.path == wrong.path && problem.line == wrong.line;
                self.run.problems.iter_mut().rev().find(same).into_iter().for_each(|problem| problem.path = path.clone());
                self.run.output[at].location = Some(Location { path, ..wrong });
            }
        }
    }

    /// The path of a file of a package of Go: the package `x.com/app/calc`
    /// is in `calc`, in `app/calc` or so on.
    fn in_package(&self, package: &str, name: &str) -> Option<String> {
        let parts: Vec<&str> = package.split('/').collect();
        let folders = (0..=parts.len()).map(|from| parts[from..].join("/"));
        let paths = folders.map(|folder| resolve_tool_path(&self.run.cwd, format!("{folder}/{name}").trim_start_matches('/')));
        paths.into_iter().find(|path| self.services.fs.is_file(path))
    }
}

/// Whether `text` names a file without a folder.
fn is_bare(text: &str, name: &str) -> bool {
    text.find(name).is_some_and(|at| !text[..at].ends_with(['/', '\\']))
}
