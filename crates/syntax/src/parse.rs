use crate::grammar::Grammar;
use crate::rope_text::chunk_from;
use aide_text::{BytePoint, Change, Rope};
use std::ops::Range;
use tree_sitter::{InputEdit, Node, Parser, Point, Tree};

/// A syntax problem found by the parser alone, before any server answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxIssue {
    pub byte_range: Range<usize>,
    pub message: String,
}

/// Parses `rope`, reusing `old_tree` (already edited) for incremental work.
///
/// Safe to call from a worker thread: it only reads the snapshot.
pub fn parse_rope(grammar: &Grammar, rope: &Rope, old_tree: Option<&Tree>) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(grammar.language()).ok()?;
    let mut read = |byte: usize, _: Point| chunk_from(rope, byte);
    parser.parse_with_options(&mut read, old_tree, None)
}

/// Tells `tree` about buffer changes so the next parse is incremental.
pub fn apply_changes(tree: &mut Tree, changes: &[Change]) {
    for change in changes {
        tree.edit(&InputEdit {
            start_byte: change.start_byte,
            old_end_byte: change.old_end_byte,
            new_end_byte: change.new_end_byte,
            start_position: to_point(change.start_point),
            old_end_position: to_point(change.old_end_point),
            new_end_position: to_point(change.new_end_point),
        });
    }
}

/// Collects `ERROR` and `MISSING` nodes, capped at `limit` issues.
pub fn syntax_errors(tree: &Tree, limit: usize) -> Vec<SyntaxIssue> {
    let mut issues = Vec::new();
    let mut stack = vec![tree.root_node()];

    while let Some(node) = stack.pop() {
        if issues.len() >= limit {
            break;
        }

        if let Some(issue) = issue_for(&node) {
            issues.push(issue);
            continue;
        }

        if node.has_error() {
            push_children(&node, &mut stack);
        }
    }

    issues.sort_by_key(|issue| issue.byte_range.start);
    issues
}

fn issue_for(node: &Node) -> Option<SyntaxIssue> {
    if node.is_missing() {
        let message = format!("missing `{}`", node.kind());
        return Some(SyntaxIssue { byte_range: node.byte_range(), message });
    }

    if node.is_error() {
        return Some(SyntaxIssue { byte_range: node.byte_range(), message: "syntax error".to_string() });
    }

    None
}

fn push_children<'a>(node: &Node<'a>, stack: &mut Vec<Node<'a>>) {
    let mut cursor = node.walk();

    for child in node.children(&mut cursor) {
        stack.push(child);
    }
}

fn to_point(point: BytePoint) -> Point {
    Point { row: point.row, column: point.column }
}
