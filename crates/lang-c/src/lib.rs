//! Built-in C and C++ language bundles.

mod cpp;
mod functions;
mod includes;
mod tests_of;

pub use cpp::CppLanguage;
pub use functions::{new_pair, outline, Function, Outline};
pub use includes::Moved;
pub use tests_of::{test_filter, tests_in};

use aide_lang::{EntryKind, EntryPoint, LanguageSupport, ParsedFile, ServerSpec};
use aide_syntax::GrammarSource;

const FUNCTIONS: &str = "(function_definition declarator: (function_declarator declarator: (identifier) @name))";

pub struct CLanguage;

/// The `main` function that is defined in a file.
fn main_of(file: &ParsedFile<'_>) -> Vec<EntryPoint> {
    let main = |name: &str, line| (name == "main").then(|| EntryPoint { kind: EntryKind::Main, name: name.to_string(), line });
    file.captures(FUNCTIONS).iter().filter_map(|capture| main(&file.text(capture), capture.start_row)).collect()
}

fn server_for(language_id: &str) -> ServerSpec {
    ServerSpec { command: "clangd".into(), args: vec!["--background-index".into()], language_id: language_id.into(), also_reads: Vec::new() }
}

impl LanguageSupport for CLanguage {
    fn config_toml(&self) -> &'static str {
        include_str!("language.toml")
    }

    fn grammar(&self) -> GrammarSource<'static> {
        GrammarSource { name: "c", language: tree_sitter_c::LANGUAGE.into(), highlights_query: tree_sitter_c::HIGHLIGHT_QUERY }
    }

    fn entry_points(&self, file: &ParsedFile<'_>) -> Vec<EntryPoint> {
        main_of(file)
    }

    fn server(&self) -> Option<ServerSpec> {
        Some(server_for("c"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_syntax::{parse_rope, Grammar};
    use aide_text::Rope;

    #[test]
    fn finds_main_definition_not_declarations() {
        let source = "int main(void);\nstatic int helper(void) { return 1; }\nint main(void) {\n    return helper();\n}\n";
        let language = CLanguage;
        let grammar = Grammar::new(language.grammar()).unwrap();
        let rope = Rope::from_str(source);
        let tree = parse_rope(&grammar, &rope, None).unwrap();
        let file = ParsedFile { path: "main.c", grammar: &grammar, tree: &tree, rope: &rope, range: None };
        let found = language.entry_points(&file);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 2);
    }
}
