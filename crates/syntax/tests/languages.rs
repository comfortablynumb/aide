use aide_syntax::{apply_changes, highlight_range, parse_rope, run_query, syntax_errors, Grammar, GrammarSource};
use aide_text::{Buffer, Edit, EditSelections, SelectionSet, Transaction};

fn rust() -> Grammar {
    Grammar::new(GrammarSource { name: "rust", language: tree_sitter_rust::LANGUAGE.into(), highlights_query: tree_sitter_rust::HIGHLIGHTS_QUERY }).unwrap()
}

fn scopes_for(grammar: &Grammar, text: &str) -> Vec<(String, String)> {
    let buffer = Buffer::from_text(text);
    let tree = parse_rope(grammar, buffer.rope(), None).unwrap();

    highlight_range(grammar, &tree, buffer.rope(), 0..text.len())
        .into_iter()
        .map(|span| (text[span.byte_range].to_string(), grammar.scope_names()[span.scope as usize].to_string()))
        .collect()
}

fn has(scopes: &[(String, String)], text: &str, scope: &str) -> bool {
    scopes.iter().any(|(t, s)| t == text && s == scope)
}

#[test]
fn highlights_rust() {
    let scopes = scopes_for(&rust(), "fn main() { let s = String::new(); s.len(); }");
    assert!(has(&scopes, "fn", "keyword"), "{scopes:?}");
    assert!(has(&scopes, "main", "function"), "{scopes:?}");
    assert!(has(&scopes, "len", "function.method"), "{scopes:?}");
    assert!(has(&scopes, "String", "type"), "{scopes:?}");
}

#[test]
fn highlights_go_and_c() {
    let go = Grammar::new(GrammarSource { name: "go", language: tree_sitter_go::LANGUAGE.into(), highlights_query: tree_sitter_go::HIGHLIGHTS_QUERY }).unwrap();
    let scopes = scopes_for(&go, "package main\nfunc main() { fmt.Println(\"hi\") }\n");
    assert!(has(&scopes, "func", "keyword"), "{scopes:?}");
    assert!(has(&scopes, "main", "function"), "{scopes:?}");
    assert!(has(&scopes, "\"hi\"", "string"), "{scopes:?}");

    let c = Grammar::new(GrammarSource { name: "c", language: tree_sitter_c::LANGUAGE.into(), highlights_query: tree_sitter_c::HIGHLIGHT_QUERY }).unwrap();
    let scopes = scopes_for(&c, "int main(void) { return puts(\"x\"); }\n");
    assert!(has(&scopes, "return", "keyword"), "{scopes:?}");
    assert!(has(&scopes, "puts", "function"), "{scopes:?}");
    assert!(has(&scopes, "int", "type"), "{scopes:?}");
}

#[test]
fn reports_syntax_errors_and_clears_them_incrementally() {
    let grammar = rust();
    let mut buffer = Buffer::from_text("fn main() { let x = ; }");
    let mut tree = parse_rope(&grammar, buffer.rope(), None).unwrap();
    assert!(!syntax_errors(&tree, 10).is_empty());

    let tx = Transaction::single(Edit::insert(20, "41 + 1"));
    let selections = EditSelections { before: SelectionSet::default(), after: SelectionSet::default() };
    let changes = buffer.apply(&tx, selections).unwrap();
    apply_changes(&mut tree, &changes);
    let tree = parse_rope(&grammar, buffer.rope(), Some(&tree)).unwrap();
    assert!(syntax_errors(&tree, 10).is_empty());
    assert_eq!(tree.root_node().end_byte(), buffer.rope().len_bytes());
}

#[test]
fn highlights_only_requested_range() {
    let grammar = rust();
    let text = "fn a() {}\nfn b() {}\nfn c() {}\n";
    let buffer = Buffer::from_text(text);
    let tree = parse_rope(&grammar, buffer.rope(), None).unwrap();
    let spans = highlight_range(&grammar, &tree, buffer.rope(), 10..20);
    assert!(!spans.is_empty());
    assert!(spans.iter().all(|span| span.byte_range.start >= 10 && span.byte_range.end <= 20));
}

#[test]
fn extra_queries_are_compiled_once_and_can_look_at_part_of_a_file() {
    let grammar = rust();
    let source = "(function_item name: (identifier) @name)";
    let query = grammar.query(source).unwrap();
    assert!(std::sync::Arc::ptr_eq(&query, &grammar.query(source).unwrap()));
    assert!(grammar.query("(nonexistent_node)").is_err());
    let buffer = Buffer::from_text("fn a() {}\nfn b() {}\nfn c() {}\n");
    let tree = parse_rope(&grammar, buffer.rope(), None).unwrap();
    let rows = |bytes| aide_syntax::run_query_in(&query, &tree, buffer.rope(), bytes).iter().map(|capture| capture.start_row).collect::<Vec<_>>();
    assert_eq!(rows(None), [0, 1, 2]);
    assert_eq!(rows(Some(10..20)), [1]);
}

#[test]
fn runs_custom_queries() {
    let grammar = rust();
    let buffer = Buffer::from_text("fn main() {}\n#[test]\nfn works() {}\n");
    let tree = parse_rope(&grammar, buffer.rope(), None).unwrap();
    let query = grammar.compile_query("(function_item name: (identifier) @name)").unwrap();
    let captures = run_query(&query, &tree, buffer.rope());
    assert_eq!(captures.len(), 2);
    assert_eq!(captures[1].start_row, 2);
    assert!(grammar.compile_query("(nonexistent_node)").is_err());
}
