//! Built-in C++ language bundle. It shares clangd with C.

use crate::{main_of, server_for, tests_in};
use aide_lang::{EntryKind, EntryPoint, LanguageSupport, ParsedFile, ServerSpec};
use aide_syntax::GrammarSource;
use std::sync::LazyLock;

/// The grammar extends the one of C, and so do its queries.
static HIGHLIGHTS: LazyLock<String> =
    LazyLock::new(|| [tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY, include_str!("cpp/highlights.scm")].join("\n"));

pub struct CppLanguage;

impl LanguageSupport for CppLanguage {
    fn config_toml(&self) -> &'static str {
        include_str!("cpp/language.toml")
    }

    fn grammar(&self) -> GrammarSource<'static> {
        GrammarSource { name: "cpp", language: tree_sitter_cpp::LANGUAGE.into(), highlights_query: &HIGHLIGHTS }
    }

    fn entry_points(&self, file: &ParsedFile<'_>) -> Vec<EntryPoint> {
        let lines = match &file.range {
            Some(range) => file.rope.byte_to_line(range.start)..file.rope.byte_to_line(range.end) + 1,
            None => 0..file.rope.len_lines(),
        };
        let tests = tests_in(file.rope, lines).into_iter().map(|(name, line)| EntryPoint { kind: EntryKind::Test, name, line });
        main_of(file).into_iter().chain(tests).collect()
    }

    fn server(&self) -> Option<ServerSpec> {
        Some(server_for("cpp"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outline;
    use aide_lang::ParsedFile;
    use aide_syntax::{highlight_range, parse_rope, Grammar, Tree};
    use aide_text::Rope;

    fn parsed(text: &str) -> (Grammar, Rope, Tree) {
        let (grammar, rope) = (Grammar::new(CppLanguage.grammar()).unwrap(), Rope::from_str(text));
        let tree = parse_rope(&grammar, &rope, None).unwrap();
        (grammar, rope, tree)
    }

    #[test]
    fn main_is_found_and_words_of_cpp_are_keywords() {
        let text = "#include <vector>\nnamespace app { class Shape { public: virtual ~Shape() = default; }; }\nint main() { auto all = std::vector<int>{1}; return 0; }\n";
        let (grammar, rope, tree) = parsed(text);
        assert!(!tree.root_node().has_error());
        let file = ParsedFile { path: "main.cpp", grammar: &grammar, tree: &tree, rope: &rope, range: None };
        assert_eq!(CppLanguage.entry_points(&file).iter().map(|entry| entry.line).collect::<Vec<_>>(), [2]);
        let spans = highlight_range(&grammar, &tree, &rope, 0..text.len());
        let scope = |word: &str| {
            let at = text.find(word).unwrap();
            spans.iter().find(|span| span.byte_range.contains(&at)).map(|span| grammar.scope_names()[span.scope as usize])
        };
        let found = ["namespace", "class", "Shape", "virtual", "return", "int main", "app"].map(scope);
        assert_eq!(found, [Some("keyword"), Some("keyword"), Some("type"), Some("keyword"), Some("keyword"), Some("type"), Some("type")]);
    }

    #[test]
    fn functions_carry_the_names_around_them() {
        let header = "namespace app {\nclass Shape {\npublic:\n    explicit Shape(int sides);\n    ~Shape();\n    int area() const;\n    bool operator==(const Shape &other) const;\n};\ntemplate <typename T> T twice(T x) { return x + x; }\n}\n";
        let (_, rope, tree) = parsed(header);
        let names = |found: &crate::Outline| found.functions.iter().map(|one| (one.name.clone(), one.has_body)).collect::<Vec<_>>();
        let declared = outline(&tree, &rope);
        let expected =
            [("app::Shape::Shape", false), ("app::Shape::~Shape", false), ("app::Shape::area", false), ("app::Shape::operator==", false), ("app::twice", true)];
        assert_eq!(names(&declared), expected.map(|(name, body)| (name.to_string(), body)));
        let (_, rope, tree) =
            parsed("namespace app {\nShape::Shape(int sides) : n(sides) {}\nint Shape::area() const { return 1; }\n}\nint app::Shape::other() { return 2; }\n");
        let defined = outline(&tree, &rope);
        assert_eq!(names(&defined).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["app::Shape::Shape", "app::Shape::area", "app::Shape::other"]);
        assert_eq!((declared.shared_with(&defined), defined.functions[1].name_at), (2, (2, 11)));
    }
}
