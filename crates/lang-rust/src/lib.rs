//! Built-in Rust language bundle.

mod modules;

pub use modules::{declaring_files, module_name, rename_module};

use aide_lang::{EntryKind, EntryPoint, LanguageSupport, ParsedFile, ServerSpec};
use aide_syntax::GrammarSource;

const FUNCTIONS: &str = "(function_item name: (identifier) @name) @function";

pub struct RustLanguage;

impl LanguageSupport for RustLanguage {
    fn config_toml(&self) -> &'static str {
        include_str!("language.toml")
    }

    fn grammar(&self) -> GrammarSource<'static> {
        GrammarSource { name: "rust", language: tree_sitter_rust::LANGUAGE.into(), highlights_query: tree_sitter_rust::HIGHLIGHTS_QUERY }
    }

    fn entry_points(&self, file: &ParsedFile<'_>) -> Vec<EntryPoint> {
        file.captures(FUNCTIONS)
            .iter()
            .filter(|capture| capture.name == "name")
            .filter_map(|capture| {
                let name = file.text(capture);
                let kind = classify(&name, &attributes_above(file, capture.start_row))?;
                Some(EntryPoint { kind, name, line: capture.start_row })
            })
            .collect()
    }

    fn server(&self) -> Option<ServerSpec> {
        Some(ServerSpec { command: "rust-analyzer".into(), args: Vec::new(), language_id: "rust".into(), also_reads: Vec::new() })
    }
}

/// Text of the contiguous attribute lines directly above `row`.
fn attributes_above(file: &ParsedFile<'_>, row: usize) -> String {
    let mut attributes = String::new();
    let mut line = row;

    while line > 0 {
        line -= 1;
        let text = file.rope.line(line).to_string();
        let trimmed = text.trim();

        if !trimmed.starts_with("#[") {
            break;
        }

        attributes.push_str(trimmed);
    }

    attributes
}

fn classify(name: &str, attributes: &str) -> Option<EntryKind> {
    let is_test = ["#[test]", "::test]", "::test(", "#[rstest"].iter().any(|marker| attributes.contains(marker));

    if is_test {
        return Some(EntryKind::Test);
    }

    if name == "main" || attributes.contains("::main]") || attributes.contains("::main(") {
        return Some(EntryKind::Main);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_syntax::{parse_rope, Grammar};
    use aide_text::Rope;

    #[test]
    fn finds_mains_and_tests() {
        let source = "fn helper() {}\n\n#[tokio::main]\nasync fn main() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n\n    #[tokio::test]\n    async fn waits() {}\n}\n";
        let language = RustLanguage;
        let grammar = Grammar::new(language.grammar()).unwrap();
        let rope = Rope::from_str(source);
        let tree = parse_rope(&grammar, &rope, None).unwrap();
        let file = ParsedFile { path: "src/main.rs", grammar: &grammar, tree: &tree, rope: &rope, range: None };
        let found = language.entry_points(&file);
        let summary: Vec<(EntryKind, &str, usize)> = found.iter().map(|e| (e.kind, e.name.as_str(), e.line)).collect();
        assert_eq!(summary, vec![(EntryKind::Main, "main", 3), (EntryKind::Test, "adds", 8), (EntryKind::Test, "waits", 11)]);
        assert_eq!(language.config().name(), "rust");
    }
}
