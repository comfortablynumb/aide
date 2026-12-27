//! The functions of a C or C++ file as they are written, and what the other
//! half of one looks like: the definition of a declaration, and back.

use aide_syntax::{Node, Tree};
use aide_text::{Rope, RopeExt};

/// A function that is declared or defined at the top level of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// With the namespaces and classes around it: `app::Shape::area`.
    pub name: String,
    /// Where the name stands, 0-based.
    pub name_at: (usize, usize),
    pub start_row: usize,
    pub end_row: usize,
    /// Defined, not only declared.
    pub has_body: bool,
    /// Seen in its own file only.
    pub is_static: bool,
    /// The opening brace has a line of its own.
    pub brace_below: bool,
    /// What a declaration says, without `;`.
    head: String,
    /// The same with a name for every parameter.
    named_head: String,
    /// What the body has to return.
    returns: Option<String>,
}

impl Function {
    /// The text that declares it.
    pub fn declaration(&self) -> String {
        format!("{};", self.head)
    }

    /// The text that defines it, with a body to fill in. The line the
    /// body begins at comes after `rows_before_body`.
    pub fn definition(&self, indent: &str, brace_below: bool) -> String {
        let brace = if brace_below { "\n{" } else { " {" };
        let body = self.returns.as_ref().map_or_else(|| indent.to_string(), |value| format!("{indent}return {value};"));
        format!("{}{brace}\n{body}\n}}", self.named_head)
    }

    pub fn rows_before_body(&self, brace_below: bool) -> usize {
        self.named_head.lines().count() + usize::from(brace_below)
    }

    pub fn covers(&self, row: usize) -> bool {
        (self.start_row..=self.end_row).contains(&row)
    }
}

/// What is needed of a C file to put something new into it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    pub functions: Vec<Function>,
    /// Row of the `#endif` of an include guard around the whole file.
    pub guard_end: Option<usize>,
    pub last_include: Option<usize>,
}

impl Outline {
    pub fn at(&self, row: usize) -> Option<&Function> {
        self.functions.iter().find(|function| function.covers(row))
    }

    pub fn find(&self, name: &str, has_body: bool) -> Option<&Function> {
        self.functions.iter().find(|function| function.name == name && function.has_body == has_body)
    }

    /// How many functions one of the two declares and the other defines.
    pub fn shared_with(&self, other: &Outline) -> usize {
        self.functions.iter().filter(|function| other.find(&function.name, !function.has_body).is_some()).count()
    }

    /// The nearest function before `function` that `other` has as well:
    /// what is new there goes behind it, so both keep one order.
    pub fn neighbour<'a>(&self, function: &Function, other: &'a Outline) -> Option<&'a Function> {
        let before = self.functions.iter().rev().filter(|known| known.end_row < function.start_row);
        before.filter_map(|known| other.find(&known.name, !function.has_body)).next()
    }
}

/// Reads the functions of a file, in their order.
pub fn outline(tree: &Tree, rope: &Rope) -> Outline {
    let mut found = Outline { guard_end: guard_end(tree.root_node()), ..Outline::default() };
    collect(tree.root_node(), (rope, ""), &mut found);
    found
}

fn children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    (0..node.child_count()).filter_map(move |index| node.child(index))
}

/// The names around what is inside a namespace or a class.
fn inside_of(node: Node<'_>, rope: &Rope, around: &str) -> String {
    node.child_by_field_name("name").map_or_else(|| around.to_string(), |name| format!("{around}{}::", text(name, rope)))
}

fn collect(parent: Node<'_>, (rope, around): (&Rope, &str), found: &mut Outline) {
    for node in children(parent) {
        match node.kind() {
            "function_definition" | "declaration" | "field_declaration" => {
                match node.child_by_field_name("type").filter(|kind| kind.child_by_field_name("body").is_some()) {
                    Some(class) => collect_inside(class, (rope, around), found),
                    None => found.functions.extend(function(node, rope).map(|one| Function { name: format!("{around}{}", one.name), ..one })),
                }
            }
            "namespace_definition" | "class_specifier" | "struct_specifier" | "union_specifier" => collect_inside(node, (rope, around), found),
            "preproc_include" => found.last_include = Some(node.start_position().row),
            "linkage_specification" | "declaration_list" | "template_declaration" => collect(node, (rope, around), found),
            kind if kind.starts_with("preproc_") => collect(node, (rope, around), found),
            _ => {}
        }
    }
}

fn collect_inside(block: Node<'_>, (rope, around): (&Rope, &str), found: &mut Outline) {
    if let Some(body) = block.child_by_field_name("body") {
        collect(body, (rope, &inside_of(block, rope, around)), found);
    }
}

/// What the name of a function can be: a plain one, that of a method, or
/// one with its class in front.
fn is_function_name(node: Node<'_>) -> bool {
    matches!(node.kind(), "identifier" | "field_identifier" | "qualified_identifier" | "destructor_name" | "operator_name")
}

/// The last part of a name: `area` of `app::Shape::area`.
fn last_part(name: Node<'_>) -> Node<'_> {
    match name.child_by_field_name("name").filter(|_| name.kind() == "qualified_identifier") {
        Some(inner) => last_part(inner),
        None => name,
    }
}

/// The last thing in the file but for comments is the guard's `#endif`.
fn guard_end(root: Node<'_>) -> Option<usize> {
    let mut parts = children(root).filter(|node| node.kind() != "comment");
    let guard = parts.next().filter(|node| node.kind() == "preproc_ifdef")?;
    let end = guard.child(guard.child_count().checked_sub(1)?)?;
    (parts.next().is_none() && end.kind() == "#endif").then(|| end.start_position().row)
}

fn text(node: Node<'_>, rope: &Rope) -> String {
    rope.byte_slice(node.byte_range()).to_string()
}

fn function(node: Node<'_>, rope: &Rope) -> Option<Function> {
    let mut declarator = node.child_by_field_name("declarator")?;
    let mut is_pointer = false;

    while matches!(declarator.kind(), "pointer_declarator" | "reference_declarator") {
        is_pointer = true;
        declarator = declarator.child_by_field_name("declarator").or_else(|| declarator.named_child(0))?;
    }

    let name = declarator.child_by_field_name("declarator").filter(|name| declarator.kind() == "function_declarator" && is_function_name(*name))?;
    let parameters = declarator.child_by_field_name("parameters")?;
    let storage: Vec<String> = children(node).filter(|child| child.kind() == "storage_class_specifier").map(|child| text(child, rope)).collect();
    let body = node.child_by_field_name("body");
    let point = rope.offset_to_point(rope.byte_to_char(last_part(name).start_byte()));
    let head = |end: String| {
        let text = rope.byte_slice(node.start_byte()..parameters.start_byte()).to_string() + &end;
        text.strip_prefix("extern").map_or(text.clone(), |rest| rest.trim_start().to_string())
    };
    Some(Function {
        name: text(name, rope),
        name_at: (point.line, point.column),
        start_row: node.start_position().row,
        end_row: node.end_position().row,
        has_body: body.is_some(),
        is_static: storage.iter().any(|word| word == "static"),
        brace_below: body.is_some_and(|body| body.start_position().row > parameters.end_position().row),
        head: head(text(parameters, rope)),
        named_head: head(named(parameters, rope)),
        returns: node.child_by_field_name("type").and_then(|kind| returned(kind, is_pointer, rope)),
    })
}

/// What a body that does nothing yet returns; nothing for `void`.
fn returned(kind: Node<'_>, is_pointer: bool, rope: &Rope) -> Option<String> {
    let name = text(kind, rope);

    match kind.kind() {
        _ if is_pointer => Some("0".to_string()),
        "primitive_type" if name == "void" => None,
        "primitive_type" | "sized_type_specifier" | "enum_specifier" => Some("0".to_string()),
        _ => Some(format!("({name}){{0}}")),
    }
}

/// The parameters, those without a name given one: a definition needs it.
fn named(parameters: Node<'_>, rope: &Rope) -> String {
    let mut result = text(parameters, rope);
    let all: Vec<Node<'_>> = children(parameters).filter(|child| child.kind() == "parameter_declaration").collect();

    // From the end, so that the places before stay right.
    for (index, parameter) in all.iter().enumerate().rev() {
        let declarator = parameter.child_by_field_name("declarator");
        let place = match declarator {
            Some(declarator) if declarator.kind().starts_with("abstract_") => name_place(declarator),
            Some(_) => continue,
            None if all.len() == 1 && text(*parameter, rope) == "void" => continue,
            None => parameter.end_byte(),
        } - parameters.start_byte();
        let space = if result[..place].ends_with(|last: char| last.is_alphanumeric() || last == '_') { " " } else { "" };
        result.insert_str(place, &format!("{space}arg{}", index + 1));
    }

    result
}

/// Where the name goes in the type of a parameter without one: behind the
/// `*` of `int (*)(int)`, before the brackets of `int[]`.
fn name_place(declarator: Node<'_>) -> usize {
    match children(declarator).find(|child| child.kind().starts_with("abstract_")) {
        Some(inner) => name_place(inner),
        None if declarator.kind() == "abstract_pointer_declarator" => declarator.end_byte(),
        None => declarator.start_byte(),
    }
}

/// The two files of a new module `name`: a guarded header, and a source
/// file that includes it.
pub fn new_pair(name: &str) -> (String, String) {
    let guard: String = name.chars().map(|letter| if letter.is_ascii_alphanumeric() { letter.to_ascii_uppercase() } else { '_' }).collect();
    // A name may not begin with a digit.
    let guard = if guard.starts_with(|first: char| first.is_ascii_digit()) { format!("H_{guard}") } else { guard };
    (format!("#ifndef {guard}_H\n#define {guard}_H\n\n#endif\n"), format!("#include \"{name}.h\"\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CLanguage;
    use aide_lang::LanguageSupport;
    use aide_syntax::{parse_rope, Grammar};

    fn read(text: &str) -> Outline {
        let (grammar, rope) = (Grammar::new(CLanguage.grammar()).unwrap(), Rope::from_str(text));
        outline(&parse_rope(&grammar, &rope, None).unwrap(), &rope)
    }

    #[test]
    fn functions_are_found_inside_guards_and_blocks() {
        let text = "#ifndef A_H\n#define A_H\n#include <stddef.h>\nextern int one(void);\nint count;\nint (*callback)(int);\n#ifdef X\ndouble *two(\n    size_t n);\n#endif\n#endif /* A_H */\n";
        let found = read(text);
        let names: Vec<(&str, usize, usize, bool)> = found.functions.iter().map(|f| (f.name.as_str(), f.start_row, f.end_row, f.has_body)).collect();
        assert_eq!(names, [("one", 3, 3, false), ("two", 7, 8, false)]);
        assert_eq!((found.guard_end, found.last_include, found.functions[1].name_at), (Some(10), Some(2), (7, 8)));
        assert_eq!(found.at(8).unwrap().name, "two");
        assert_eq!(read("extern \"C\" {\nint f(void);\n}\nint x;\n").functions[0].name, "f");
        assert_eq!(read("#ifdef A\n#endif\nint x;\n").guard_end, None, "the condition is not around the whole file");
    }

    #[test]
    fn a_definition_names_its_parameters_and_returns_something() {
        let definition = |text: &str| read(text).functions[0].definition("    ", false);
        assert_eq!(definition("void run(void);"), "void run(void) {\n    \n}");
        assert_eq!(definition("extern int add(int, const char *);"), "int add(int arg1, const char *arg2) {\n    return 0;\n}");
        assert_eq!(definition("int each(int[], int (*)(int), int n);"), "int each(int arg1[], int (*arg2)(int), int n) {\n    return 0;\n}");
        assert_eq!(definition("char *name(void) __attribute__((pure));"), "char *name(void) {\n    return 0;\n}");
        assert_eq!(definition("struct point at(int x);"), "struct point at(int x) {\n    return (struct point){0};\n}");
        let below = &read("point_t at(int x,\n           int y);").functions[0];
        assert_eq!(below.definition("\t", true), "point_t at(int x,\n           int y)\n{\n\treturn (point_t){0};\n}");
        assert_eq!(below.rows_before_body(true), 3);
    }

    #[test]
    fn a_declaration_is_the_head_of_the_definition() {
        let found = read("static int twice(int x)\n{\n    return x * 2;\n}\nunsigned long size(void) { return 1; }\n");
        assert_eq!(found.functions[0].declaration(), "static int twice(int x);");
        assert!(found.functions[0].is_static && found.functions[0].brace_below && !found.functions[1].brace_below);
        assert_eq!(found.functions[1].declaration(), "unsigned long size(void);");
    }

    #[test]
    fn what_is_new_goes_behind_the_same_neighbour() {
        let header = read("int a(void);\nint b(void);\nint c(void);\n");
        let source = read("int c(void) { return 0; }\nint a(void) { return 0; }\n");
        assert_eq!(header.neighbour(&header.functions[1], &source).unwrap().name, "a");
        assert!(header.neighbour(&header.functions[0], &source).is_none());
    }

    #[test]
    fn a_new_pair_has_a_guard_and_an_include() {
        assert_eq!(new_pair("my-list"), ("#ifndef MY_LIST_H\n#define MY_LIST_H\n\n#endif\n".to_string(), "#include \"my-list.h\"\n".to_string()));
        assert!(new_pair("2d").0.starts_with("#ifndef H_2D_H\n"));
    }
}
