//! A selection over lines of text that are no document: a terminal, or
//! the rendered view of a Markdown file.

use std::ops::Range;

/// A line, and a column in it.
pub(crate) type Place = (usize, usize);

/// Where a selection started and where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlaceSelection {
    pub anchor: Place,
    pub head: Place,
}

impl PlaceSelection {
    pub fn ordered(&self) -> (Place, Place) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The selected columns of `line`, of `cols` it has.
    pub fn columns(&self, line: usize, cols: usize) -> Range<usize> {
        let (start, end) = self.ordered();

        if line < start.0 || line > end.0 {
            return 0..0;
        }

        let from = if line == start.0 { start.1 } else { 0 };
        let to = if line == end.0 { end.1 } else { cols };
        from.min(cols)..to.min(cols)
    }
}
