use crate::change::{describe_change, Change};
use crate::error::TextError;
use ropey::Rope;
use serde::{Deserialize, Serialize};

/// Which side of an insertion a mapped offset sticks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bias {
    Left,
    Right,
}

/// Replaces the chars in `start..end` with `text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

impl Edit {
    pub fn new(start: usize, end: usize, text: impl Into<String>) -> Self {
        Self { start, end, text: text.into() }
    }

    pub fn insert(at: usize, text: impl Into<String>) -> Self {
        Self::new(at, at, text)
    }

    pub fn delete(start: usize, end: usize) -> Self {
        Self::new(start, end, "")
    }

    fn inserted_len(&self) -> usize {
        self.text.chars().count()
    }

    fn removed_len(&self) -> usize {
        self.end - self.start
    }

    fn is_noop(&self) -> bool {
        self.start == self.end && self.text.is_empty()
    }
}

/// A set of edits applied atomically. Edits are expressed in the coordinates
/// of the buffer *before* the transaction, sorted and non-overlapping, which
/// is what multi-cursor editing needs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Transaction {
    edits: Vec<Edit>,
}

/// Result of applying a transaction to a rope.
#[derive(Debug, Clone)]
pub struct Applied {
    /// Transaction that restores the previous content.
    pub inverse: Transaction,
    /// One record per edit, valid when replayed in this order.
    pub changes: Vec<Change>,
}

impl Transaction {
    /// Builds a transaction, sorting the edits and rejecting overlaps.
    pub fn new(mut edits: Vec<Edit>) -> Result<Self, TextError> {
        edits.retain(|edit| !edit.is_noop());
        edits.sort_by_key(|edit| edit.start);
        validate_edits(&edits)?;
        Ok(Self { edits })
    }

    pub fn single(edit: Edit) -> Self {
        let edits = if edit.is_noop() { Vec::new() } else { vec![edit] };
        Self { edits }
    }

    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// Applies every edit to `rope` and returns the inverse and change records.
    pub fn apply(&self, rope: &mut Rope) -> Result<Applied, TextError> {
        self.check_bounds(rope.len_chars())?;
        let inverse = self.invert(rope);
        let mut changes = Vec::with_capacity(self.edits.len());

        for edit in self.edits.iter().rev() {
            changes.push(describe_change(rope, edit));
            rope.remove(edit.start..edit.end);
            rope.insert(edit.start, &edit.text);
        }

        Ok(Applied { inverse, changes })
    }

    /// Maps an offset in the old buffer to the matching offset in the new one.
    pub fn map_offset(&self, offset: usize, bias: Bias) -> usize {
        let mut delta: isize = 0;

        for edit in &self.edits {
            if offset < edit.start {
                break;
            }

            let new_start = (edit.start as isize + delta) as usize;
            let stays_left = bias == Bias::Left || edit.removed_len() > 0;

            if offset == edit.start && stays_left {
                return new_start;
            }

            if offset >= edit.end {
                delta += edit.inserted_len() as isize - edit.removed_len() as isize;
                continue;
            }

            return match bias {
                Bias::Left => new_start,
                Bias::Right => new_start + edit.inserted_len(),
            };
        }

        (offset as isize + delta) as usize
    }

    fn check_bounds(&self, len: usize) -> Result<(), TextError> {
        match self.edits.last() {
            Some(edit) if edit.end > len => Err(TextError::OutOfBounds { offset: edit.end, len }),
            _ => Ok(()),
        }
    }

    fn invert(&self, rope: &Rope) -> Transaction {
        let mut delta: isize = 0;
        let mut edits = Vec::with_capacity(self.edits.len());

        for edit in &self.edits {
            let start = (edit.start as isize + delta) as usize;
            let removed = rope.slice(edit.start..edit.end).to_string();
            edits.push(Edit::new(start, start + edit.inserted_len(), removed));
            delta += edit.inserted_len() as isize - edit.removed_len() as isize;
        }

        Transaction { edits }
    }
}

fn validate_edits(edits: &[Edit]) -> Result<(), TextError> {
    for edit in edits {
        if edit.start > edit.end {
            return Err(TextError::InvertedRange { start: edit.start, end: edit.end });
        }
    }

    for pair in edits.windows(2) {
        if pair[0].end > pair[1].start {
            return Err(TextError::OverlappingEdits);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, edits: Vec<Edit>) -> (String, Transaction) {
        let mut rope = Rope::from_str(text);
        let applied = Transaction::new(edits).unwrap().apply(&mut rope).unwrap();
        (rope.to_string(), applied.inverse)
    }

    #[test]
    fn applies_multiple_edits_in_old_coordinates() {
        let (text, _) = apply("abc def", vec![Edit::insert(0, "X"), Edit::new(4, 7, "Y")]);
        assert_eq!(text, "Xabc Y");
    }

    #[test]
    fn inverse_restores_original() {
        let original = "hello world\nsecond line";
        let mut rope = Rope::from_str(original);
        let tx = Transaction::new(vec![Edit::new(0, 5, "bye"), Edit::insert(11, "!"), Edit::delete(12, 18)]).unwrap();
        let applied = tx.apply(&mut rope).unwrap();
        assert_eq!(rope.to_string(), "bye world!\n line");
        applied.inverse.apply(&mut rope).unwrap();
        assert_eq!(rope.to_string(), original);
    }

    #[test]
    fn rejects_overlap_and_out_of_bounds() {
        let overlap = Transaction::new(vec![Edit::new(0, 3, ""), Edit::new(2, 4, "")]);
        assert_eq!(overlap.unwrap_err(), TextError::OverlappingEdits);
        let mut rope = Rope::from_str("ab");
        let result = Transaction::single(Edit::delete(1, 9)).apply(&mut rope);
        assert_eq!(result.unwrap_err(), TextError::OutOfBounds { offset: 9, len: 2 });
    }

    #[test]
    fn maps_offsets_around_insert() {
        let tx = Transaction::single(Edit::insert(3, "xx"));
        assert_eq!(tx.map_offset(2, Bias::Right), 2);
        assert_eq!(tx.map_offset(3, Bias::Left), 3);
        assert_eq!(tx.map_offset(3, Bias::Right), 5);
        assert_eq!(tx.map_offset(4, Bias::Left), 6);
    }

    #[test]
    fn maps_offsets_through_replace_and_delete() {
        let tx = Transaction::new(vec![Edit::new(2, 6, "Z"), Edit::delete(8, 10)]).unwrap();
        assert_eq!(tx.map_offset(2, Bias::Right), 2);
        assert_eq!(tx.map_offset(4, Bias::Left), 2);
        assert_eq!(tx.map_offset(4, Bias::Right), 3);
        assert_eq!(tx.map_offset(6, Bias::Left), 3);
        assert_eq!(tx.map_offset(9, Bias::Right), 5);
        assert_eq!(tx.map_offset(12, Bias::Left), 7);
    }

    #[test]
    fn drops_noop_edits() {
        let tx = Transaction::new(vec![Edit::insert(1, "")]).unwrap();
        assert!(tx.is_empty());
    }
}
