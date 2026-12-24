use crate::rope_text::RopeText;
use aide_text::Rope;
use std::ops::Range;
use tree_sitter::{Query, QueryCursor, StreamingIterator, Tree};

/// One capture produced by [`run_query`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryCaptureInfo {
    /// Index of the match this capture belongs to.
    pub match_index: usize,
    pub pattern_index: usize,
    pub name: String,
    pub kind: String,
    pub byte_range: Range<usize>,
    pub start_row: usize,
}

/// Runs `query` over the whole tree and returns every capture in order.
pub fn run_query(query: &Query, tree: &Tree, rope: &Rope) -> Vec<QueryCaptureInfo> {
    run_query_in(query, tree, rope, None)
}

/// Runs `query` over the nodes that touch `bytes` (the whole tree when
/// `None`): what is shown of a long file is found without reading it all.
pub fn run_query_in(query: &Query, tree: &Tree, rope: &Rope, bytes: Option<Range<usize>>) -> Vec<QueryCaptureInfo> {
    let mut cursor = QueryCursor::new();

    if let Some(bytes) = bytes {
        cursor.set_byte_range(bytes);
    }

    let mut matches = cursor.matches(query, tree.root_node(), RopeText(rope));
    let names = query.capture_names();
    let mut result = Vec::new();
    let mut match_index = 0;

    while let Some(query_match) = matches.next() {
        for capture in query_match.captures {
            result.push(QueryCaptureInfo {
                match_index,
                pattern_index: query_match.pattern_index,
                name: names[capture.index as usize].to_string(),
                kind: capture.node.kind().to_string(),
                byte_range: capture.node.byte_range(),
                start_row: capture.node.start_position().row,
            });
        }

        match_index += 1;
    }

    result
}

/// The bytes of the name at `byte`, or of the path of an `#include`
/// there: what can be asked for its definition.
pub fn name_at(tree: &Tree, byte: usize) -> Option<Range<usize>> {
    let node = tree.root_node().descendant_for_byte_range(byte, byte)?;

    if node.kind().contains("identifier") && !node.kind().starts_with("scoped") {
        return Some(node.byte_range());
    }

    let include = std::iter::successors(Some(node), |node| node.parent()).take(3).find(|node| node.kind() == "preproc_include")?;
    include.child_by_field_name("path").map(|path| path.byte_range()).filter(|path| path.contains(&byte) || path.end == byte)
}

/// First and last row of the innermost node around `row` whose kind
/// `wanted` accepts (e.g. the function a line belongs to).
pub fn enclosing_rows(tree: &Tree, row: usize, wanted: impl Fn(&str) -> bool) -> Option<(usize, usize)> {
    let point = tree_sitter::Point { row, column: 0 };
    let end = tree_sitter::Point { row, column: usize::MAX / 2 };
    let mut node = tree.root_node().descendant_for_point_range(point, end)?;

    loop {
        if wanted(node.kind()) {
            return Some((node.start_position().row, node.end_position().row));
        }

        node = node.parent()?;
    }
}
