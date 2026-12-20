use crate::edit::{Bias, Transaction};
use serde::{Deserialize, Serialize};

/// A cursor (`anchor == head`) or a selected range. `head` is the moving end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    /// Column remembered across vertical moves.
    #[serde(default)]
    pub goal_column: Option<usize>,
}

impl Selection {
    pub fn cursor(offset: usize) -> Self {
        Self { anchor: offset, head: offset, goal_column: None }
    }

    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal_column: None }
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// Moves the head; keeps the anchor only when `extend` is set.
    pub fn moved_to(&self, head: usize, extend: bool) -> Self {
        let anchor = if extend { self.anchor } else { head };
        Self { anchor, head, goal_column: None }
    }

    fn overlaps(&self, other: &Selection) -> bool {
        if self.is_empty() || other.is_empty() {
            return self.start() <= other.end() && other.start() <= self.end();
        }

        self.start() < other.end() && other.start() < self.end()
    }

    fn merged(&self, other: &Selection) -> Selection {
        let start = self.start().min(other.start());
        let end = self.end().max(other.end());

        if self.is_reversed() {
            return Selection::new(end, start);
        }

        Selection::new(start, end)
    }
}

/// Sorted, non-overlapping selections with one primary. Never empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionSet {
    items: Vec<Selection>,
    primary: usize,
}

impl Default for SelectionSet {
    fn default() -> Self {
        Self::single(Selection::cursor(0))
    }
}

impl SelectionSet {
    pub fn single(selection: Selection) -> Self {
        Self { items: vec![selection], primary: 0 }
    }

    /// Builds a set from any list; the last entry becomes the primary.
    pub fn from_vec(items: Vec<Selection>) -> Self {
        if items.is_empty() {
            return Self::default();
        }

        let primary = items.len() - 1;
        let mut set = Self { items, primary };
        set.normalize();
        set
    }

    /// Builds a set keeping `primary` (an index into `items`) as primary.
    pub fn with_primary(items: Vec<Selection>, primary: usize) -> Self {
        if items.is_empty() {
            return Self::default();
        }

        let primary = primary.min(items.len() - 1);
        let mut set = Self { items, primary };
        set.normalize();
        set
    }

    pub fn items(&self) -> &[Selection] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn primary(&self) -> Selection {
        self.items[self.primary]
    }

    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// Adds a selection and makes it the primary.
    pub fn push(&mut self, selection: Selection) {
        self.items.push(selection);
        self.primary = self.items.len() - 1;
        self.normalize();
    }

    /// Drops every selection but the primary.
    pub fn collapse_to_primary(&mut self) {
        let primary = self.primary();
        self.items = vec![primary];
        self.primary = 0;
    }

    /// Returns a new set with `f` applied to each selection.
    pub fn map(&self, f: impl FnMut(&Selection) -> Selection) -> Self {
        let mut set = Self { items: self.items.iter().map(f).collect(), primary: self.primary };
        set.normalize();
        set
    }

    /// Carries the selections through `transaction`, clamped to `len`.
    pub fn map_through(&self, transaction: &Transaction, len: usize) -> Self {
        self.map(|selection| {
            let anchor = transaction.map_offset(selection.anchor, Bias::Right).min(len);
            let head = transaction.map_offset(selection.head, Bias::Right).min(len);
            Selection::new(anchor, head)
        })
    }

    /// Clamps every offset into `0..=len`.
    pub fn clamped(&self, len: usize) -> Self {
        self.map(|selection| Selection { anchor: selection.anchor.min(len), head: selection.head.min(len), goal_column: selection.goal_column })
    }

    fn normalize(&mut self) {
        let primary = self.items[self.primary];
        self.items.sort_by_key(|selection| (selection.start(), selection.end()));
        let mut merged: Vec<Selection> = Vec::with_capacity(self.items.len());

        for selection in self.items.drain(..) {
            match merged.last_mut() {
                Some(last) if last.overlaps(&selection) => *last = last.merged(&selection),
                _ => merged.push(selection),
            }
        }

        self.primary = merged.iter().position(|selection| selection.start() <= primary.start() && primary.end() <= selection.end()).unwrap_or(0);
        self.items = merged;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edit;

    #[test]
    fn merges_overlapping_and_duplicate_cursors() {
        let set = SelectionSet::from_vec(vec![Selection::new(5, 9), Selection::cursor(2), Selection::cursor(2), Selection::new(8, 12)]);
        assert_eq!(set.items(), &[Selection::cursor(2), Selection::new(5, 12)]);
        assert_eq!(set.primary(), Selection::new(5, 12));
    }

    #[test]
    fn touching_ranges_stay_separate() {
        let set = SelectionSet::from_vec(vec![Selection::new(0, 3), Selection::new(3, 6)]);
        assert_eq!(set.len(), 2);
    }

    #[test]
    fn maps_through_transaction() {
        let set = SelectionSet::from_vec(vec![Selection::cursor(1), Selection::cursor(4)]);
        let tx = Transaction::new(vec![Edit::insert(1, "ab"), Edit::insert(4, "ab")]).unwrap();
        let mapped = set.map_through(&tx, 100);
        assert_eq!(mapped.items(), &[Selection::cursor(3), Selection::cursor(8)]);
    }

    #[test]
    fn collapse_keeps_primary() {
        let mut set = SelectionSet::from_vec(vec![Selection::cursor(1), Selection::cursor(9)]);
        set.collapse_to_primary();
        assert_eq!(set.items(), &[Selection::cursor(9)]);
    }
}
