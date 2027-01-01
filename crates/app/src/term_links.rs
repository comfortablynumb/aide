//! Paths and addresses in a terminal: while Ctrl (Cmd on macOS) is held
//! the one under the mouse is a link, and a click opens it.

use crate::ide::Ide;
use crate::run::Location;
use crate::target::Target;
use crate::term_select::{text_of, word_at};
use crate::term_session::{TermPlace, TermSession};
use aide_runner::frame_in;
use aide_term::{goes_on, Cell};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

/// What a link leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Goal {
    File(Location),
    Page(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TermLink {
    pub place: TermPlace,
    /// The row under the mouse, counted from the oldest of the history.
    pub line: usize,
    pub columns: Range<usize>,
    /// The parts on other rows, when the line was wrapped.
    pub rest: Vec<(usize, Range<usize>)>,
    goal: Goal,
}

/// A line of a terminal wrapped over more rows than this is read in part.
const MOST_ROWS: usize = 16;

/// What a program wrote as one line, which may take several rows.
struct WholeLine {
    cells: Vec<Cell>,
    /// The number of each row, and how many cells it has.
    rows: Vec<(usize, usize)>,
}

impl WholeLine {
    /// The line that the row `line` is a part of.
    fn around(session: &TermSession, line: usize) -> Self {
        let wraps = |line: usize| goes_on(session.cells(line));
        let first = (line.saturating_sub(MOST_ROWS)..line).rev().take_while(|before| wraps(*before)).last().unwrap_or(line);
        let end = session.screen.history_len() + session.screen.size().0;
        let last = (line..end.min(line + MOST_ROWS)).find(|row| !wraps(*row)).unwrap_or(line);
        let rows: Vec<(usize, &[Cell])> = (first..=last).map(|row| (row, session.cells(row))).collect();
        Self { cells: rows.iter().flat_map(|(_, cells)| cells.iter().cloned()).collect(), rows: rows.iter().map(|(row, cells)| (*row, cells.len())).collect() }
    }

    /// Where the row `line` starts in it.
    fn start_of(&self, line: usize) -> usize {
        self.rows.iter().take_while(|(row, _)| *row < line).map(|(_, length)| length).sum()
    }

    /// The columns on each row that `columns` of the whole line are.
    fn parts(&self, columns: &Range<usize>) -> Vec<(usize, Range<usize>)> {
        let part = |(line, length): &(usize, usize)| {
            let start = self.start_of(*line);
            let on_row = columns.start.max(start)..columns.end.min(start + length);
            (!on_row.is_empty()).then(|| (*line, on_row.start - start..on_row.end - start))
        };
        self.rows.iter().filter_map(part).collect()
    }
}

/// `path`, `path:12`, `path:12:5` and `path(12,5)`.
static PLACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)(?::(\d+)(?::(\d+))?(?::.*)?|\((\d+)(?:,\s?(\d+))?\).*)?$").expect("a valid pattern"));

/// What a word of a terminal is without the marks around it, and how
/// many characters were left out before it.
fn bare(word: &str) -> (usize, &str) {
    let start = word.trim_start_matches(['"', '\'', '`', '(', '[', '<', '{']);
    let end = start.trim_end_matches(['"', '\'', '`', ']', '>', '}', ',', ';', ':', '.']);
    // A bracket that belongs to `path(12,5)` stays.
    let end = if end.ends_with(')') && !end.contains('(') { end.trim_end_matches(')') } else { end };
    (word.chars().count() - start.chars().count(), end)
}

/// The path in `text`, with the line and column behind it.
fn split_place(text: &str) -> Option<(&str, usize, usize)> {
    let found = PLACE.captures(text)?;
    let number = |a: usize, b: usize| found.get(a).or(found.get(b)).and_then(|digits| digits.as_str().parse().ok()).unwrap_or(1);
    Some((found.get(1)?.as_str(), number(2, 4), number(3, 5)))
}

/// The columns that the characters `chars` of a line take up: wide ones
/// take two each.
fn columns_of(cells: &[Cell], chars: &Range<usize>) -> Range<usize> {
    let column = |index: usize| cells.iter().enumerate().filter(|(_, cell)| !cell.is_spacer()).nth(index).map_or(cells.len(), |(column, _)| column);
    column(chars.start)..column(chars.end)
}

impl Ide {
    /// A path as a program wrote it: absolute, from the project folder,
    /// or the end of the path of exactly one file.
    fn written_path(&self, path: &str, place: TermPlace) -> Option<String> {
        let path = path.replace('\\', "/");
        let workspace = self.workspace.as_ref();
        let root = if place == TermPlace::Agent { self.agent_home() } else { workspace.map(|workspace| workspace.root.clone()) };
        let direct = root.map(|root| format!("{root}/{path}")).into_iter().chain([path.clone()]);

        if let Some(found) = direct.map(|path| aide_workspace::normalize_path(&path)).find(|path| path.contains('/') && self.services.fs.is_file(path)) {
            return Some(found);
        }

        // Git writes `a/` and `b/` before the paths of a diff.
        let ending = path.trim_start_matches("./");
        let ending = ending.strip_prefix("a/").or(ending.strip_prefix("b/")).unwrap_or(ending);

        if !ending.contains('.') || ending.len() < 4 {
            return None;
        }

        let ending = format!("/{ending}");
        let mut fits = workspace?.index.files().filter(|file| file.ends_with(&ending));
        let (file, None) = (fits.next()?, fits.next()) else {
            return None;
        };
        Some(file.to_string())
    }

    /// The link under the mouse in a terminal.
    pub(crate) fn term_link(&self) -> Option<TermLink> {
        let position = self.input.pointer?;
        let place = match self.target_at(position)? {
            Target::TermArea(place) => place,
            Target::AgentArea => TermPlace::Agent,
            _ => return None,
        };
        let (session, area) = (self.term(place)?, self.term_rect(place));

        if !area.contains(position) {
            return None;
        }

        let row = ((position.y - area.y) / self.metrics.line) as usize;
        let column = ((position.x - area.x) / self.metrics.cell) as usize;
        let line = session.first_line() + row.min(session.screen.size().0.saturating_sub(1));
        // To the right of the text there is nothing.
        session.cells(line).get(column)?;
        let whole = WholeLine::around(session, line);
        let (columns, goal) = self.link_in(&whole.cells, whole.start_of(line) + column, place)?;
        let (mut here, rest): (Vec<_>, Vec<_>) = whole.parts(&columns).into_iter().partition(|(row, _)| *row == line);
        Some(TermLink { place, line, columns: here.pop()?.1, rest, goal })
    }

    /// What the cell `column` of a whole line leads to, and the columns
    /// that do.
    fn link_in(&self, cells: &[Cell], column: usize, place: TermPlace) -> Option<(Range<usize>, Goal)> {
        let named = frame_in(&text_of(cells)).filter(|frame| columns_of(cells, &frame.columns).contains(&column));

        if let Some((path, frame)) = named.and_then(|frame| Some((self.written_path(&frame.path, place)?, frame))) {
            return Some((columns_of(cells, &frame.columns), Goal::File(Location { path, line: frame.line, column: frame.column })));
        }

        let word = word_at(cells, column);
        let written = text_of(&cells[word.clone()]);
        let (skipped, text) = bare(&written);
        let columns = word.start + skipped..(word.start + skipped + text.chars().count()).min(cells.len());

        if !columns.contains(&column) {
            return None;
        }

        let goal = match text.starts_with("https://") || text.starts_with("http://") {
            true => Goal::Page(text.to_string()),
            false => {
                let (path, line, column) = split_place(text)?;
                Goal::File(Location { path: self.written_path(path, place)?, line, column })
            }
        };
        Some((columns, goal))
    }

    /// Opens the link that is shown under the mouse.
    pub(crate) fn follow_term_link(&mut self) -> bool {
        let Some(link) = self.input.link.term.take() else {
            return false;
        };
        let opened = match &link.goal {
            Goal::Page(address) => self.services.system.open_url(address),
            Goal::File(location) => self.open_location(location).map_err(|error| error.to_string()),
        };

        if opened.is_ok() && matches!(link.goal, Goal::File(_)) {
            self.agent.page.shown = false;
        }

        self.status_of(opened);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services_with, TestSystem};
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::{InputEvent, Modifiers, MouseButton, Point};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    #[test]
    fn a_place_is_a_path_with_numbers_behind_it() {
        assert_eq!(split_place("src/a.rs:12:5"), Some(("src/a.rs", 12, 5)));
        assert_eq!(split_place("C:\\w\\a.c(12,5)"), Some(("C:\\w\\a.c", 12, 5)));
        assert_eq!(split_place("C:/w/a.go:7"), Some(("C:/w/a.go", 7, 1)));
        assert_eq!(split_place("a.c:3:9:error"), Some(("a.c", 3, 9)));
        assert_eq!(split_place("a.c"), Some(("a.c", 1, 1)));
        assert_eq!((bare("(src/a.rs:1),"), bare("`a.c(1,2):")), ((1, "src/a.rs:1"), (1, "a.c(1,2)")));
    }

    fn ide(written: &str) -> Ide {
        let host = MockProcessHost::new().on("zsh", MockRun::ok(""));
        let fs = MemoryFs::new()
            .with_file("/w/crates/app/src/deep.rs", "one\ntwo\nthree\n")
            .with_file("/w/a/mod.rs", "")
            .with_file("/w/b/mod.rs", "")
            .with_file("/w/.aide/settings.toml", "[terminal]\nprogram = [\"zsh\"]\n");
        let mut ide = Ide::new(test_services_with(fs, host));
        ide.open_folder("/w").unwrap();
        ide.new_shell_tab(None).unwrap();
        ide.paint();
        ide.terminal.tabs.active_mut().unwrap().feed(written.as_bytes());
        ide.paint();
        ide
    }

    fn over(ide: &mut Ide, column: usize) -> Point {
        let area = ide.term_rect(TermPlace::Shell);
        let position = Point::new(area.x + (column as f32 + 0.5) * ide.metrics.cell, area.y + 0.5 * ide.metrics.line);
        ide.handle_input(InputEvent::MouseMove { position });
        position
    }

    #[test]
    fn ctrl_and_a_click_open_the_place() {
        let mut ide = ide("  --> src/deep.rs:2:3 and mod.rs:1");
        over(&mut ide, 9);
        assert_eq!(ide.input.link.term, None, "Ctrl is not held");
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        assert_eq!(ide.input.link.term.as_ref().map(|link| link.columns.clone()), Some(6..21));
        over(&mut ide, 28);
        assert_eq!(ide.input.link.term, None, "several files are called so");
        let position = over(&mut ide, 9);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::CTRL });
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/crates/app/src/deep.rs"));
        assert_eq!(ide.caret_line(), 1);
    }

    #[test]
    fn the_place_in_the_stack_of_an_interpreter_is_a_link() {
        let mut ide = ide("  File \"/w/crates/app/src/deep.rs\", line 3, in main\r\n\tat app.Deep.run(deep.rs:2)");
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        over(&mut ide, 40);
        let link = ide.input.link.term.clone().expect("the number behind the path belongs to it");
        assert_eq!((link.columns, link.goal), (8..42, Goal::File(Location { path: "/w/crates/app/src/deep.rs".into(), line: 3, column: 1 })));
    }

    #[test]
    fn a_path_wrapped_over_two_rows_is_one_link() {
        let mut ide = ide("");
        let cols = ide.term(TermPlace::Shell).unwrap().screen.size().1;
        let blanks = " ".repeat(cols - 10);
        ide.terminal.tabs.active_mut().unwrap().feed(format!("{blanks}/w/crates/app/src/deep.rs:2").as_bytes());
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        over(&mut ide, cols - 3);
        let link = ide.input.link.term.clone().unwrap();
        assert_eq!((link.columns, link.rest), (cols - 10..cols, vec![(link.line + 1, 0..17)]));
        assert_eq!(link.goal, Goal::File(Location { path: "/w/crates/app/src/deep.rs".into(), line: 2, column: 1 }));
    }

    #[test]
    fn an_address_opens_in_the_browser() {
        let mut ide = ide("see https://example.com/a.");
        let system = Arc::new(TestSystem::default());
        ide.services.system = system.clone();
        ide.handle_input(InputEvent::Modifiers(Modifiers::CTRL));
        over(&mut ide, 8);
        assert!(ide.follow_term_link());
        assert_eq!(*system.opened.lock().unwrap(), ["https://example.com/a"]);
    }
}
