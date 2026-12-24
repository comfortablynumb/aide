//! Code folding: blocks of lines hidden behind their first line. What can
//! be folded is told by the indentation, so it works in every language
//! and costs nothing to keep up to date.

use aide_text::{Change, Rope, RopeExt};

/// Lines looked at for a line with text, to tell whether one can fold.
const LOOKAHEAD: usize = 50;

/// Hides the lines after `first`, up to and including `last`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fold {
    pub first: usize,
    pub last: usize,
}

impl Fold {
    fn hides(&self, line: usize) -> bool {
        line > self.first && line <= self.last
    }

    fn hidden(&self) -> usize {
        self.last - self.first
    }
}

/// The folds of a view: in order, none inside another.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Folds(Vec<Fold>);

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The fold whose first line is `line`.
    pub fn at(&self, line: usize) -> Option<Fold> {
        self.0.binary_search_by_key(&line, |fold| fold.first).ok().map(|index| self.0[index])
    }

    fn hiding(&self, line: usize) -> Option<Fold> {
        let before = self.0.partition_point(|fold| fold.first < line);
        self.0[..before].last().copied().filter(|fold| fold.hides(line))
    }

    pub fn is_hidden(&self, line: usize) -> bool {
        self.hiding(line).is_some()
    }

    /// `line`, or when it is hidden the line its block is folded into.
    pub fn shown(&self, line: usize) -> usize {
        self.hiding(line).map_or(line, |fold| fold.first)
    }

    /// Folds a block; folds inside it become part of it.
    pub fn add(&mut self, fold: Fold) {
        self.0.retain(|other| !(fold.first..=fold.last).contains(&other.first));
        let at = self.0.partition_point(|other| other.first < fold.first);
        self.0.insert(at, fold);
    }

    pub fn remove(&mut self, first: usize) {
        self.0.retain(|fold| fold.first != first);
    }

    /// Opens whatever hides `line`.
    pub fn reveal(&mut self, line: usize) {
        self.0.retain(|fold| !fold.hides(line));
    }

    /// How many lines before `line` are hidden.
    pub fn hidden_before(&self, line: usize) -> usize {
        self.0.iter().take_while(|fold| fold.first < line).map(|fold| fold.last.min(line - 1) - fold.first).sum()
    }

    /// How many lines are hidden in all.
    pub fn hidden(&self) -> usize {
        self.0.iter().map(Fold::hidden).sum()
    }

    /// How many rows below line `top` the later line `line` is; both are
    /// shown. Only the folds between them are looked at.
    pub fn rows_between(&self, top: usize, line: usize) -> usize {
        let from = self.0.partition_point(|fold| fold.first < top);
        let hidden: usize = self.0[from..].iter().take_while(|fold| fold.first < line).map(Fold::hidden).sum();
        (line - top).saturating_sub(hidden)
    }

    /// The number of the row that shows `line`, from the start of the text.
    pub fn row_of(&self, line: usize) -> usize {
        let line = self.shown(line);
        line - self.hidden_before(line)
    }

    /// The line `rows` shown lines after `line`, or before it when
    /// negative. Goes past the end of the text: the caller knows it.
    pub fn step(&self, line: usize, rows: isize) -> usize {
        if self.is_empty() {
            return line.saturating_add_signed(rows);
        }

        self.line_of_row(self.row_of(line).saturating_add_signed(rows))
    }

    /// The line shown as number `row`, counted from the start of the text.
    pub fn line_of_row(&self, row: usize) -> usize {
        let mut line = row;

        for fold in &self.0 {
            if fold.first >= line {
                break;
            }

            line += fold.hidden();
        }

        line
    }

    /// Keeps the folds on their lines after the text was changed. A block
    /// is opened when its own lines changed, not when only its first line
    /// was edited in place.
    pub fn follow(&mut self, changes: &[Change]) {
        for change in changes {
            let (start, old_end, new_end) = (change.start_point.row, change.old_end_point.row, change.new_end_point.row);
            // The whole first line moves when the change ends where it begins.
            let moves = |fold: &Fold| fold.first > old_end || (fold.first == old_end && (start < old_end || change.old_end_point.column == 0));
            let in_place = |fold: &Fold| start == fold.first && old_end == start && new_end == start;
            self.0.retain(|fold| moves(fold) || start > fold.last || in_place(fold));

            for fold in self.0.iter_mut().filter(|fold| moves(fold)) {
                fold.first = fold.first - old_end + new_end;
                fold.last = fold.last - old_end + new_end;
            }
        }
    }
}

/// The indentation of a line in cells; `None` for a blank line.
pub(crate) fn indent_of(rope: &Rope, line: usize, tab_width: usize) -> Option<usize> {
    let mut cells = 0;

    for c in rope.line(line).chars() {
        match c {
            ' ' => cells += 1,
            '\t' => cells += tab_width - cells % tab_width,
            '\r' | '\n' => return None,
            _ => return Some(cells),
        }
    }

    None
}

/// Whether the lines after `line` are indented deeper than it.
pub fn can_fold(rope: &Rope, line: usize, tab_width: usize) -> bool {
    let Some(own) = indent_of(rope, line, tab_width) else {
        return false;
    };
    let end = (line + 1 + LOOKAHEAD).min(rope.line_count());
    (line + 1..end).find_map(|next| indent_of(rope, next, tab_width)).is_some_and(|next| next > own)
}

/// The block that begins at `line`: the deeper lines after it, without
/// the blank ones at its end.
pub fn block_at(rope: &Rope, line: usize, tab_width: usize) -> Option<Fold> {
    let own = indent_of(rope, line, tab_width).filter(|_| can_fold(rope, line, tab_width))?;
    let mut last = line;

    for next in line + 1..rope.line_count() {
        match indent_of(rope, next, tab_width) {
            Some(indent) if indent <= own => break,
            Some(_) => last = next,
            None => {}
        }
    }

    Some(Fold { first: line, last })
}

/// The innermost block with `line` in it: the one it begins, or the one
/// around it.
pub fn block_around(rope: &Rope, line: usize, tab_width: usize) -> Option<Fold> {
    if let Some(block) = block_at(rope, line, tab_width) {
        return Some(block);
    }

    let own = indent_of(rope, line, tab_width).unwrap_or(usize::MAX);
    let outer = (0..line).rev().find(|before| indent_of(rope, *before, tab_width).is_some_and(|indent| indent < own))?;
    block_at(rope, outer, tab_width).filter(|block| block.hides(line))
}

/// Every outermost block of the text.
pub fn outer_blocks(rope: &Rope, tab_width: usize) -> Folds {
    let mut folds = Vec::new();
    let mut line = 0;

    while line < rope.line_count() {
        let block = block_at(rope, line, tab_width);
        line = block.map_or(line, |block| block.last) + 1;
        folds.extend(block);
    }

    Folds(folds)
}

/// The cells at which indent guides are drawn on `line`: every level
/// left of its text. A blank line has those of the lines around it.
pub fn guides_of(rope: &Rope, line: usize, tab_width: usize) -> std::iter::StepBy<std::ops::Range<usize>> {
    let near = |mut lines: Box<dyn Iterator<Item = usize>>| lines.find_map(|line| indent_of(rope, line, tab_width)).unwrap_or(0);
    let indent = indent_of(rope, line, tab_width).unwrap_or_else(|| {
        let before = near(Box::new((line.saturating_sub(LOOKAHEAD)..line).rev()));
        before.min(near(Box::new(line + 1..(line + LOOKAHEAD).min(rope.line_count()))))
    });
    (0..indent).step_by(tab_width.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_text::{Buffer, Edit, EditSelections, SelectionSet, Transaction};

    const CODE: &str = "fn a() {\n    if x {\n        y();\n    }\n\n    z();\n}\n\nfn b() {\n    c();\n}\n";

    fn edited(folds: &mut Folds, edit: Edit) {
        let mut buffer = Buffer::from_text(CODE);
        let selections = EditSelections { before: SelectionSet::default(), after: SelectionSet::default() };
        let changes = buffer.apply(&Transaction::new(vec![edit]).unwrap(), selections).unwrap();
        folds.follow(&changes);
    }

    #[test]
    fn blocks_are_the_deeper_lines_after_a_line() {
        let rope = Rope::from_str(CODE);
        assert_eq!(block_at(&rope, 0, 4), Some(Fold { first: 0, last: 5 }));
        assert_eq!(block_at(&rope, 1, 4), Some(Fold { first: 1, last: 2 }));
        assert_eq!((block_at(&rope, 2, 4), can_fold(&rope, 6, 4), can_fold(&rope, 7, 4)), (None, false, false));
        assert_eq!(block_around(&rope, 2, 4), Some(Fold { first: 1, last: 2 }));
        assert_eq!(block_around(&rope, 5, 4), Some(Fold { first: 0, last: 5 }));
        assert_eq!(block_around(&rope, 6, 4), None);
        assert_eq!(outer_blocks(&rope, 4).0, [Fold { first: 0, last: 5 }, Fold { first: 8, last: 9 }]);
    }

    #[test]
    fn lines_and_rows_are_translated() {
        let folds = outer_blocks(&Rope::from_str(CODE), 4);
        let shown: Vec<usize> = (0..6).map(|row| folds.line_of_row(row)).collect();
        assert_eq!(shown, [0, 6, 7, 8, 10, 11]);
        assert_eq!(shown.iter().map(|line| line - folds.hidden_before(*line)).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
        assert_eq!((folds.step(0, 1), folds.step(10, -1), folds.step(6, -5), folds.hidden()), (6, 8, 0, 6));
        assert_eq!((folds.shown(3), folds.shown(6), folds.is_hidden(5), folds.is_hidden(0)), (0, 6, true, false));
        assert_eq!((folds.rows_between(0, 8), folds.rows_between(6, 11), Folds::default().step(3, -5)), (3, 4, 0));
    }

    #[test]
    fn folding_a_block_takes_in_the_folds_inside() {
        let mut folds = Folds::default();
        folds.add(Fold { first: 1, last: 2 });
        folds.add(Fold { first: 8, last: 9 });
        folds.add(Fold { first: 0, last: 5 });
        assert_eq!(folds.0, [Fold { first: 0, last: 5 }, Fold { first: 8, last: 9 }]);
        folds.reveal(9);
        assert!(folds.at(8).is_none() && folds.at(0).is_some());
    }

    #[test]
    fn folds_move_with_the_text_and_open_when_their_lines_change() {
        let all = outer_blocks(&Rope::from_str(CODE), 4);
        let mut folds = all.clone();
        edited(&mut folds, Edit::insert(0, "// one\n// two\n"));
        assert_eq!(folds.0, [Fold { first: 2, last: 7 }, Fold { first: 10, last: 11 }]);
        let mut folds = all.clone();
        edited(&mut folds, Edit::insert(4, "bc"));
        assert_eq!(folds, all, "the first line may be edited in place");
        let mut folds = all.clone();
        edited(&mut folds, Edit::insert(12, "\n"));
        assert_eq!(folds.0, [Fold { first: 9, last: 10 }]);
    }

    #[test]
    fn guides_go_through_blank_lines() {
        let rope = Rope::from_str(CODE);
        assert_eq!(guides_of(&rope, 2, 4).collect::<Vec<_>>(), [0, 4]);
        assert_eq!(guides_of(&rope, 4, 4).collect::<Vec<_>>(), [0]);
        assert_eq!(guides_of(&rope, 7, 4).count(), 0);
    }
}
