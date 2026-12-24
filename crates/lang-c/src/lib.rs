//! Built-in C language bundle.

mod functions;

pub use functions::{new_pair, outline, Function, Outline};

use aide_lang::{EntryKind, EntryPoint, LanguageSupport, ParsedFile, ServerSpec};
use aide_syntax::GrammarSource;

const FUNCTIONS: &str = "(function_definition declarator: (function_declarator declarator: (identifier) @name))";

pub struct CLanguage;

impl LanguageSupport for CLanguage {
    fn config_toml(&self) -> &'static str {
        include_str!("language.toml")
    }

    fn grammar(&self) -> GrammarSource<'static> {
        GrammarSource { name: "c", language: tree_sitter_c::LANGUAGE.into(), highlights_query: tree_sitter_c::HIGHLIGHT_QUERY }
    }

    fn entry_points(&self, file: &ParsedFile<'_>) -> Vec<EntryPoint> {
        file.captures(FUNCTIONS)
            .iter()
            .filter(|capture| file.text(capture) == "main")
            .map(|capture| EntryPoint { kind: EntryKind::Main, name: "main".to_string(), line: capture.start_row })
            .collect()
    }

    fn server(&self) -> Option<ServerSpec> {
        Some(ServerSpec { command: "clangd".into(), args: vec!["--background-index".into()], language_id: "c".into() })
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
