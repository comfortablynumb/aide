//! The conflicts git leaves in a file after a merge: both versions of a
//! passage between lines of `<<<<<<<`, `=======` and `>>>>>>>`.

use std::ops::Range;

/// Length of the marks at the start of the lines.
const MARK: usize = 7;

/// One conflict; lines are counted from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The line with `<<<<<<<`.
    pub start: usize,
    /// The line with `|||||||`, when git was told to write what both
    /// sides started from.
    pub base: Option<usize>,
    /// The line with `=======`.
    pub middle: usize,
    /// The line with `>>>>>>>`.
    pub end: usize,
    /// What git calls the two sides: a branch, a commit.
    pub current: String,
    pub incoming: String,
}

/// Which version of the passage stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The one of the branch that is merged into.
    Current,
    /// The one that comes in with the merge.
    Incoming,
    /// Both, the current one first.
    Both,
}

impl Conflict {
    pub fn current_lines(&self) -> Range<usize> {
        self.start + 1..self.base.unwrap_or(self.middle)
    }

    pub fn incoming_lines(&self) -> Range<usize> {
        self.middle + 1..self.end
    }

    /// The lines that stay.
    pub fn kept(&self, keep: Keep) -> Vec<Range<usize>> {
        match keep {
            Keep::Current => vec![self.current_lines()],
            Keep::Incoming => vec![self.incoming_lines()],
            Keep::Both => vec![self.current_lines(), self.incoming_lines()],
        }
    }

    pub fn contains(&self, line: usize) -> bool {
        (self.start..=self.end).contains(&line)
    }
}

/// The rest of a line that starts with seven of `mark`.
fn marked(line: &str, mark: char) -> Option<&str> {
    let rest = line.trim_end();
    let label = rest.get(MARK..)?;
    (rest.chars().take(MARK).all(|c| c == mark) && (label.is_empty() || label.starts_with(' '))).then(|| label.trim())
}

/// The complete conflicts in a text, in order.
pub fn find_conflicts<L: AsRef<str>>(lines: impl Iterator<Item = L>) -> Vec<Conflict> {
    let mut found = Vec::new();
    // Start, name of the side, base and middle of the one being read.
    let mut open: Option<(Conflict, bool)> = None;

    for (index, line) in lines.enumerate() {
        let line = line.as_ref();

        if let Some(label) = marked(line, '<') {
            let conflict = Conflict { start: index, base: None, middle: 0, end: 0, current: label.to_string(), incoming: String::new() };
            open = Some((conflict, false));
            continue;
        }

        let Some((conflict, halfway)) = &mut open else {
            continue;
        };

        if !*halfway && conflict.base.is_none() && marked(line, '|').is_some() {
            conflict.base = Some(index);
        } else if !*halfway && marked(line, '=') == Some("") {
            conflict.middle = index;
            *halfway = true;
        } else if let Some(label) = marked(line, '>').filter(|_| *halfway) {
            (conflict.end, conflict.incoming) = (index, label.to_string());
            found.extend(open.take().map(|(conflict, _)| conflict));
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "a\n<<<<<<< HEAD\nours\n=======\ntheirs 1\ntheirs 2\n>>>>>>> topic: x\nb\n<<<<<<< one\n||||||| base\nwas\n=======\nnew\n>>>>>>> two\n";

    #[test]
    fn both_sides_and_what_they_started_from_are_found() {
        let found = find_conflicts(TEXT.lines());
        let names: Vec<_> = found.iter().map(|conflict| (conflict.current.as_str(), conflict.incoming.as_str())).collect();
        assert_eq!(names, [("HEAD", "topic: x"), ("one", "two")]);
        assert_eq!((found[0].kept(Keep::Both), found[0].contains(6), found[0].contains(7)), (vec![2..3, 4..6], true, false));
        assert_eq!((found[1].current_lines(), found[1].incoming_lines(), found[1].base), (9..9, 12..13, Some(9)));
    }

    #[test]
    fn a_line_under_a_title_and_half_a_conflict_are_none() {
        assert!(find_conflicts("Title\n=======\n>>>>>>> x\n<<<<<<<< eight\n<<<<<<< open\ntext\n=======\n".lines()).is_empty());
    }
}
