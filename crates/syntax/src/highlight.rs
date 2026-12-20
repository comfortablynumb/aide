use crate::grammar::Grammar;
use crate::rope_text::RopeText;
use aide_text::Rope;
use std::ops::Range;
use tree_sitter::{QueryCursor, StreamingIterator, Tree};

/// A run of bytes painted with one highlight scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    pub byte_range: Range<usize>,
    /// Index into [`Grammar::scope_names`].
    pub scope: u32,
}

/// Highlights `byte_range` only, so cost follows the viewport, not the file.
///
/// Returned spans are sorted and never overlap: inner nodes override outer
/// ones, and for one node the later pattern wins unless it is the generic
/// `variable` fallback.
pub fn highlight_range(grammar: &Grammar, tree: &Tree, rope: &Rope, byte_range: Range<usize>) -> Vec<HighlightSpan> {
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(byte_range.clone());
    let mut captures = cursor.captures(grammar.highlights(), tree.root_node(), RopeText(rope));
    let fallback = fallback_scope(grammar);
    let mut painter = Painter::default();

    while let Some((query_match, capture_index)) = captures.next() {
        let capture = query_match.captures[*capture_index];
        let range = clip(capture.node.byte_range(), &byte_range);

        if range.start < range.end {
            painter.paint(range, capture.index, Some(capture.index) == fallback);
        }
    }

    painter.spans
}

fn fallback_scope(grammar: &Grammar) -> Option<u32> {
    grammar.scope_names().iter().position(|name| *name == "variable").map(|index| index as u32)
}

fn clip(range: Range<usize>, bounds: &Range<usize>) -> Range<usize> {
    range.start.max(bounds.start)..range.end.min(bounds.end)
}

/// Keeps a sorted, non-overlapping span list while captures are painted on.
#[derive(Default)]
struct Painter {
    spans: Vec<HighlightSpan>,
}

impl Painter {
    fn paint(&mut self, range: Range<usize>, scope: u32, is_fallback: bool) {
        if is_fallback && self.covers_exactly(&range) {
            return;
        }

        let first = self.spans.partition_point(|span| span.byte_range.end <= range.start);
        let mut tail = self.spans.split_off(first);
        let mut after = Vec::new();

        for span in tail.drain(..) {
            self.keep_outside(span, &range, &mut after);
        }

        self.spans.push(HighlightSpan { byte_range: range, scope });
        self.spans.append(&mut after);
    }

    fn covers_exactly(&self, range: &Range<usize>) -> bool {
        self.spans.iter().rev().take(8).any(|span| span.byte_range == *range)
    }

    fn keep_outside(&mut self, span: HighlightSpan, range: &Range<usize>, after: &mut Vec<HighlightSpan>) {
        if span.byte_range.start < range.start {
            let left = span.byte_range.start..range.start.min(span.byte_range.end);
            self.spans.push(HighlightSpan { byte_range: left, scope: span.scope });
        }

        if span.byte_range.end > range.end {
            let right = range.end.max(span.byte_range.start)..span.byte_range.end;
            after.push(HighlightSpan { byte_range: right, scope: span.scope });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(painter: &Painter) -> Vec<(usize, usize, u32)> {
        painter.spans.iter().map(|span| (span.byte_range.start, span.byte_range.end, span.scope)).collect()
    }

    #[test]
    fn inner_span_splits_outer() {
        let mut painter = Painter::default();
        painter.paint(0..10, 1, false);
        painter.paint(3..5, 2, false);
        assert_eq!(spans(&painter), vec![(0, 3, 1), (3, 5, 2), (5, 10, 1)]);
    }

    #[test]
    fn later_pattern_replaces_same_node_unless_fallback() {
        let mut painter = Painter::default();
        painter.paint(2..6, 1, false);
        painter.paint(2..6, 2, false);
        painter.paint(2..6, 9, true);
        assert_eq!(spans(&painter), vec![(2, 6, 2)]);
    }

    #[test]
    fn disjoint_spans_stay_sorted() {
        let mut painter = Painter::default();
        painter.paint(0..2, 1, false);
        painter.paint(4..6, 1, false);
        painter.paint(2..4, 3, false);
        assert_eq!(spans(&painter), vec![(0, 2, 1), (2, 4, 3), (4, 6, 1)]);
    }
}
