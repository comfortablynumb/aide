//! The tests in a C++ file: GoogleTest, Catch2 and doctest. They are found
//! by the macros that begin a line, so a file needs no build for it.

use aide_text::Rope;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `TEST(Suite, name)`
    Google,
    /// One test for each of several values: `All/Suite.name/0`.
    GoogleValues,
    /// One test for each of several types: `Suite/0.name`.
    GoogleTypes,
    /// `TEST_CASE("name")`, of Catch2 or doctest.
    Named,
    /// The same for several types: `name - int`.
    NamedTypes,
}

const MACROS: [(&str, Kind); 11] = [
    ("TEST", Kind::Google),
    ("TEST_F", Kind::Google),
    ("TEST_P", Kind::GoogleValues),
    ("TYPED_TEST", Kind::GoogleTypes),
    ("TYPED_TEST_P", Kind::GoogleTypes),
    ("TEST_CASE", Kind::Named),
    ("SCENARIO", Kind::Named),
    ("TEST_CASE_METHOD", Kind::Named),
    ("TEST_CASE_FIXTURE", Kind::Named),
    ("TEMPLATE_TEST_CASE", Kind::NamedTypes),
    ("DOCTEST_TEST_CASE", Kind::Named),
];
/// How many lines the name may be behind the macro.
const REACH: usize = 3;

struct Test {
    name: String,
    kind: Kind,
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// The first text in quotes.
fn quoted(text: &str) -> Option<String> {
    let (mut name, mut escaped) = (String::new(), false);

    for c in text.split_once('"')?.1.chars() {
        match (escaped, c) {
            (false, '\\') => escaped = true,
            (false, '"') => return Some(name.trim().to_string()).filter(|name| !name.is_empty()),
            _ => {
                name.push(c);
                escaped = false;
            }
        }
    }

    None
}

/// The test that begins at the start of `text`.
fn test_at(text: &str) -> Option<Test> {
    let text = text.trim_start();
    let (name, arguments) = text.split_once('(')?;
    let kind = MACROS.iter().find(|(known, _)| *known == name.trim_end())?.1;

    if matches!(kind, Kind::Named | Kind::NamedTypes) {
        return Some(Test { name: quoted(arguments)?, kind });
    }

    let (suite, rest) = arguments.split_once(',')?;
    let (suite, test) = (suite.trim(), rest.split_once(')')?.0.trim());
    (is_name(suite) && is_name(test)).then(|| Test { name: format!("{suite}.{test}"), kind })
}

/// The tests that begin in `lines`, with their lines.
pub fn tests_in(rope: &Rope, lines: Range<usize>) -> Vec<(String, usize)> {
    let last = rope.len_lines();
    let begins = |line: usize| {
        let first = rope.line(line).chars().find(|c| !c.is_whitespace());
        matches!(first, Some('T' | 'S' | 'D'))
    };
    let text = |line: usize| (line..(line + REACH).min(last)).map(|line| rope.line(line).to_string()).collect::<String>();
    (lines.start..lines.end.min(last)).filter(|line| begins(*line)).filter_map(|line| Some((test_at(&text(line))?.name, line))).collect()
}

/// The arguments that make a test program run only the test `name`, which
/// is in a file with this text.
pub fn test_filter(text: &str, name: &str) -> Vec<String> {
    let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1));
    let found = starts.filter_map(|at| test_at(&text[at..])).find(|test| test.name == name);
    let guess = if name.contains('.') && !name.contains(' ') { Kind::Google } else { Kind::Named };
    let kind = found.map_or(guess, |test| test.kind);
    let google = |filter: String| {
        let disabled = name.contains("DISABLED_").then(|| "--gtest_also_run_disabled_tests".to_string());
        std::iter::once(format!("--gtest_filter={filter}")).chain(disabled).collect()
    };

    match (kind, name.split_once('.')) {
        (Kind::GoogleValues, _) => google(format!("*{name}/*")),
        (Kind::GoogleTypes, Some((suite, test))) => google(format!("*{suite}/*.{test}")),
        (Kind::Google | Kind::GoogleTypes, _) => google(name.to_string()),
        (Kind::Named | Kind::NamedTypes, _) => vec![named_filter(text, (name, kind))],
    }
}

/// Catch2 takes the name as it is, doctest behind an option; a comma would
/// begin the next name.
fn named_filter(text: &str, (name, kind): (&str, Kind)) -> String {
    let doctest = text.contains("doctest");
    let special: &[char] = if doctest { &[',', '\\'] } else { &[',', '[', '\\', '"', '*'] };
    let escaped: String = name.chars().flat_map(|c| special.contains(&c).then_some('\\').into_iter().chain([c])).collect();
    let after = if kind == Kind::NamedTypes { " - *" } else { "" };
    // A scenario has a word of its own before the name.
    let before = if text.lines().any(|line| line.trim_start().starts_with("SCENARIO") && line.contains(name)) { "*" } else { "" };
    format!("{}{before}{escaped}{after}", if doctest { "--test-case=" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "#include <gtest/gtest.h>\nTEST(Sum, adds) {\n}\nTEST_F(Stack,\n       pops) {}\n// TEST(No, no)\nTEST_P(Many, works) {}\n\
                        TYPED_TEST(Kinds, fits) {}\nTEST_CASE(\"a \\\"b\\\", c\", \"[tag]\") {}\nSCENARIO(\"it rains\") {}\nTEST(Broken\nSTATIC_ASSERT(x, y);\n";

    #[test]
    fn tests_are_found_by_their_macros() {
        let rope = Rope::from_str(TEXT);
        let found = tests_in(&rope, 0..rope.len_lines());
        let expected = [("Sum.adds", 1), ("Stack.pops", 3), ("Many.works", 6), ("Kinds.fits", 7), ("a \"b\", c", 8), ("it rains", 9)];
        assert_eq!(found, expected.map(|(name, line)| (name.to_string(), line)));
        assert_eq!(tests_in(&rope, 2..4).len(), 1);
    }

    #[test]
    fn each_framework_is_asked_its_way() {
        let filter = |name| test_filter(TEXT, name).join(" ");
        assert_eq!(filter("Sum.adds"), "--gtest_filter=Sum.adds");
        assert_eq!(filter("Many.works"), "--gtest_filter=*Many.works/*");
        assert_eq!(filter("Kinds.fits"), "--gtest_filter=*Kinds/*.fits");
        assert_eq!(filter("a \"b\", c"), "a \\\"b\\\"\\, c");
        assert_eq!(filter("it rains"), "*it rains");
        assert_eq!(filter("Sum.DISABLED_x"), "--gtest_filter=Sum.DISABLED_x --gtest_also_run_disabled_tests");
        assert_eq!(test_filter("#include \"doctest.h\"\nTEST_CASE(\"one, two\") {}", "one, two"), ["--test-case=one\\, two"]);
    }
}
