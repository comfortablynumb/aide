//! The named blocks of a program around a place: modules, types and
//! functions, read from the syntax tree without a language server.

use aide_text::Rope;
use tree_sitter::{Node, Tree};

/// A named block, by the zero-based rows it goes over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedScope {
    pub kind: &'static str,
    pub name: String,
    /// The row its name is on.
    pub row: usize,
    pub end_row: usize,
}

fn text_of(node: Node, rope: &Rope) -> String {
    let text = rope.byte_slice(node.byte_range()).to_string();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a scope of this kind of node is called; `None` for other nodes.
fn kind_of(node: &str) -> Option<&'static str> {
    Some(match node {
        "mod_item" => "module",
        "impl_item" => "impl",
        "trait_item" => "trait",
        "namespace_definition" => "namespace",
        "class_specifier" => "class",
        "struct_item" | "struct_specifier" => "struct",
        "enum_item" | "enum_specifier" => "enum",
        "union_item" | "union_specifier" => "union",
        "function_item" | "function_declaration" | "function_definition" => "function",
        "method_declaration" => "method",
        "macro_definition" => "macro",
        "type_spec" | "type_definition" => "type",
        _ => return None,
    })
}

/// The name that a declarator of C ends in: `*(*name)(int)` is `name`.
fn declared<'a>(node: Node<'a>) -> Option<Node<'a>> {
    let mut at = node.child_by_field_name("declarator")?;

    while !at.kind().ends_with("identifier") && !matches!(at.kind(), "destructor_name" | "operator_name") {
        at = at.child_by_field_name("declarator").or_else(|| at.named_child(0))?;
    }

    Some(at)
}

/// `impl Trait for Type`, without the bounds and the body.
fn impl_name(node: Node, rope: &Rope) -> Option<String> {
    let kind = text_of(node.child_by_field_name("type")?, rope);
    let of = node.child_by_field_name("trait").map(|of| format!("{} for ", text_of(of, rope)));
    Some(format!("impl {}{kind}", of.unwrap_or_default()))
}

/// A method of Go with the type it belongs to: `(*Server) Run`.
fn method_name(node: Node, rope: &Rope) -> Option<String> {
    let name = text_of(node.child_by_field_name("name")?, rope);
    let receiver = node.child_by_field_name("receiver").and_then(|list| list.named_child(0)?.child_by_field_name("type"));
    Some(receiver.map_or(name.clone(), |receiver| format!("({}) {name}", text_of(receiver, rope))))
}

fn scope_of(node: Node, rope: &Rope) -> Option<NamedScope> {
    let kind = kind_of(node.kind())?;
    let field = |name: &str| node.child_by_field_name(name);
    let (name, row) = match node.kind() {
        "impl_item" => (impl_name(node, rope)?, node.start_position().row),
        "method_declaration" => (method_name(node, rope)?, node.start_position().row),
        "function_definition" => declared(node).map(|name| (text_of(name, rope), name.start_position().row))?,
        "type_definition" => {
            // `typedef struct { ... } Name`: the block itself has no name.
            field("type").filter(|kind| kind.child_by_field_name("body").is_some() && kind.child_by_field_name("name").is_none())?;
            (text_of(declared(node)?, rope), node.start_position().row)
        }
        "struct_specifier" | "enum_specifier" | "union_specifier" | "class_specifier" => {
            field("body")?;
            field("name").map(|name| (text_of(name, rope), name.start_position().row))?
        }
        _ => field("name").map(|name| (text_of(name, rope), name.start_position().row))?,
    };
    Some(NamedScope { kind, name, row, end_row: node.end_position().row })
}

/// The innermost node at the first character of row `row` that is no
/// white space.
fn node_at<'a>(tree: &'a Tree, rope: &Rope, row: usize) -> Option<Node<'a>> {
    let blank = rope.get_line(row)?.chars().take_while(|letter| letter.is_whitespace() && *letter != '\n').map(char::len_utf8).sum::<usize>();
    let byte = rope.line_to_byte(row) + blank;
    tree.root_node().descendant_for_byte_range(byte, byte)
}

/// The scopes around the first character of row `row`, the outermost
/// first.
pub fn scopes_at(tree: &Tree, rope: &Rope, row: usize) -> Vec<NamedScope> {
    let mut node = node_at(tree, rope, row);
    let mut scopes = Vec::new();

    while let Some(at) = node {
        scopes.extend(scope_of(at, rope));
        node = at.parent();
    }

    scopes.reverse();
    scopes
}

/// How deep scopes are looked for in what is no scope itself: lists of
/// declarations, `#if` blocks, a `type (...)` group.
const DEPTH: usize = 5;

fn collect(node: Node, rope: &Rope, (depth, found): (usize, &mut Vec<NamedScope>)) {
    let mut cursor = node.walk();

    for child in node.named_children(&mut cursor) {
        match scope_of(child, rope) {
            Some(scope) => found.push(scope),
            None if depth > 0 => collect(child, rope, (depth - 1, found)),
            None => {}
        }
    }
}

/// The scopes directly inside `parent`, or the outermost of the file.
pub fn scopes_in(tree: &Tree, rope: &Rope, parent: Option<&NamedScope>) -> Vec<NamedScope> {
    let mut found = Vec::new();
    let mut node = Some(tree.root_node());

    if let Some(parent) = parent {
        node = node_at(tree, rope, parent.row);

        while node.is_some_and(|at| scope_of(at, rope).as_ref() != Some(parent)) {
            node = node.and_then(|at| at.parent());
        }
    }

    if let Some(node) = node {
        collect(node, rope, (DEPTH, &mut found));
    }

    found
}
