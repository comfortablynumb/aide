//! Built-in Go language bundle.

use aide_lang::{EntryKind, EntryPoint, LanguageSupport, ParsedFile, ServerSpec};
use aide_syntax::GrammarSource;

const FUNCTIONS: &str = "(function_declaration name: (identifier) @name)";
const PACKAGE: &str = "(package_clause (package_identifier) @package)";

pub struct GoLanguage;

impl LanguageSupport for GoLanguage {
    fn config_toml(&self) -> &'static str {
        include_str!("language.toml")
    }

    fn grammar(&self) -> GrammarSource<'static> {
        GrammarSource { name: "go", language: tree_sitter_go::LANGUAGE.into(), highlights_query: tree_sitter_go::HIGHLIGHTS_QUERY }
    }

    fn entry_points(&self, file: &ParsedFile<'_>) -> Vec<EntryPoint> {
        let is_main_package = file.captures(PACKAGE).first().is_some_and(|capture| file.text(capture) == "main");
        let is_test_file = file.path.ends_with("_test.go");

        file.captures(FUNCTIONS)
            .iter()
            .filter_map(|capture| {
                let name = file.text(capture);
                let kind = classify(&name, is_main_package, is_test_file)?;
                Some(EntryPoint { kind, name, line: capture.start_row })
            })
            .collect()
    }

    fn server(&self) -> Option<ServerSpec> {
        let also_reads = ["mod", "sum", "work"].map(String::from).to_vec();
        Some(ServerSpec { command: "gopls".into(), args: Vec::new(), language_id: "go".into(), also_reads })
    }
}

fn classify(name: &str, is_main_package: bool, is_test_file: bool) -> Option<EntryKind> {
    if is_test_file {
        let is_test = ["Test", "Benchmark", "Fuzz", "Example"].iter().any(|prefix| name.starts_with(prefix));
        return is_test.then_some(EntryKind::Test);
    }

    (name == "main" && is_main_package).then_some(EntryKind::Main)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_syntax::{parse_rope, Grammar};
    use aide_text::Rope;

    fn entry_points(path: &str, source: &str) -> Vec<(EntryKind, String)> {
        let language = GoLanguage;
        let grammar = Grammar::new(language.grammar()).unwrap();
        let rope = Rope::from_str(source);
        let tree = parse_rope(&grammar, &rope, None).unwrap();
        let file = ParsedFile { path, grammar: &grammar, tree: &tree, rope: &rope, range: None };
        language.entry_points(&file).into_iter().map(|entry| (entry.kind, entry.name)).collect()
    }

    #[test]
    fn finds_main_only_in_main_package() {
        assert_eq!(entry_points("main.go", "package main\nfunc main() {}\nfunc helper() {}\n"), vec![(EntryKind::Main, "main".to_string())]);
        assert!(entry_points("lib.go", "package lib\nfunc main() {}\n").is_empty());
    }

    #[test]
    fn finds_tests_in_test_files() {
        let found = entry_points("x_test.go", "package x\nfunc TestAdd(t *testing.T) {}\nfunc helper() {}\n");
        assert_eq!(found, vec![(EntryKind::Test, "TestAdd".to_string())]);
    }
}
