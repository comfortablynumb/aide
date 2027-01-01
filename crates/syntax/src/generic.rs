//! Highlighting from the characters of a line for the languages of
//! `langs.rs`: comments, strings, numbers, the words of the language,
//! and what its kind of file has besides (tags, keys, targets).

use crate::langs::{Flavor, Lang, LANGS};
use crate::lexical::LexSpan;
use crate::more_langs::MORE;

/// The entry for a file, by its whole name or its extension, both in
/// lower case; its index in the table.
pub(crate) fn lang_for(name: &str, extension: &str) -> Option<u8> {
    let named = |lang: &Lang| lang.files.iter().any(|file| file.strip_suffix('*').map_or(*file == name, |prefix| name.starts_with(prefix)));
    let by_name = all().position(named);
    let found = by_name.or_else(|| all().position(|lang| !extension.is_empty() && lang.extensions.contains(&extension)));
    found.map(|index| index as u8)
}

pub(crate) fn lang(index: u8) -> &'static Lang {
    let index = index as usize;
    LANGS.get(index).unwrap_or_else(|| &MORE[index - LANGS.len()])
}

fn all() -> impl Iterator<Item = &'static Lang> {
    LANGS.iter().chain(MORE)
}

/// Extensions of the files of the language called `name`.
pub(crate) fn extensions_of(name: &str) -> &'static [&'static str] {
    // A file without an extension of its own still counts as one.
    let named = |lang: &Lang| if lang.extensions.is_empty() { lang.files } else { lang.extensions };
    all().find(|lang| lang.name == name).map_or(&[], named)
}

/// The coloured parts of `line`, which starts inside a block comment
/// when `in_comment` is set.
pub(crate) fn lex_generic(lang: &Lang, line: &str, in_comment: bool) -> Vec<LexSpan> {
    let mut spans = Vec::new();
    let mut at = 0;

    if let Some((_, close)) = lang.block.filter(|_| in_comment) {
        at = line.find(close).map_or(line.len(), |end| end + close.len());
        spans.push(LexSpan { range: 0..at, scope: "comment" });
    }

    at = match lang.flavor {
        Flavor::Diff => return diff_line(line),
        Flavor::Ini => ini_start(lang, line, at, &mut spans),
        Flavor::Make => make_start(line, at, &mut spans),
        Flavor::Css => css_start(line, at, &mut spans),
        Flavor::Code | Flavor::Markup => at,
    };
    tokens(lang, line, at, &mut spans);
    spans
}

/// Colours the rest of the line from `at`, token by token.
fn tokens(lang: &Lang, line: &str, mut at: usize, spans: &mut Vec<LexSpan>) {
    while at < line.len() {
        let (length, scope) = match lang.flavor {
            Flavor::Markup => markup_token(lang, &line[at..]),
            _ => token(lang, line, at),
        };
        spans.extend(scope.map(|scope| LexSpan { range: at..at + length, scope }));
        at += length.max(1);

        while !line.is_char_boundary(at) {
            at += 1;
        }
    }
}

/// Whether a line comment starts at `at`. A `#` needs room before it
/// (`a#b` is no comment), `//` is not the one of `http://`, and a word
/// (`rem`) or `::` only counts at the start of the line.
fn comment_at(lang: &Lang, line: &str, at: usize) -> bool {
    let (before, rest) = (line[..at].chars().next_back(), &line[at..]);
    let starts = |mark: &str| match lang.ignore_case {
        true => rest.get(..mark.len()).is_some_and(|start| start.eq_ignore_ascii_case(mark)),
        false => rest.starts_with(mark),
    };
    let allowed = |mark: &str| match mark {
        "#" | ";" => before.is_none_or(char::is_whitespace),
        "//" => before != Some(':'),
        _ if mark == "::" || mark.starts_with(char::is_alphabetic) => line[..at].trim().is_empty(),
        _ => true,
    };
    lang.line_comments.iter().any(|mark| starts(mark) && allowed(mark))
}

/// The length of the token at `at`, and its scope if it has a colour.
fn token(lang: &Lang, line: &str, at: usize) -> (usize, Option<&'static str>) {
    let rest = &line[at..];
    let first = rest.chars().next().unwrap_or(' ');

    match first {
        _ if comment_at(lang, line, at) => (rest.len(), Some("comment")),
        _ if lang.block.is_some_and(|(open, _)| rest.starts_with(open)) => (block_len(lang, rest), Some("comment")),
        _ if lang.quotes.contains(first) => (quoted_len(rest, first), Some("string")),
        '$' if lang.dollar => variable(rest),
        '@' if lang.at_names => (1 + name_len(&rest[1..]), Some("attribute")),
        _ if first.is_ascii_digit() => (number_len(rest), Some("number")),
        _ if first.is_alphabetic() || first == '_' => word(lang, rest),
        _ => (first.len_utf8(), None),
    }
}

fn block_len(lang: &Lang, rest: &str) -> usize {
    let (open, close) = lang.block.unwrap_or(("", ""));
    rest[open.len()..].find(close).map_or(rest.len(), |end| open.len() + end + close.len())
}

/// Bytes of the string that starts `rest`, its closing quote included;
/// the whole rest when it does not close on this line.
fn quoted_len(rest: &str, quote: char) -> usize {
    let mut escaped = false;

    for (index, c) in rest.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            c if c == quote => return index + c.len_utf8(),
            _ => {}
        }
    }

    rest.len()
}

fn name_len(text: &str) -> usize {
    text.char_indices().find(|(_, c)| !(c.is_alphanumeric() || *c == '_')).map_or(text.len(), |(index, _)| index)
}

/// `$name`, `${name}` and `$(name)`, and the one-character variables
/// of shells and Makefiles (`$@`, `$<`); a lone `$` is left alone.
fn variable(rest: &str) -> (usize, Option<&'static str>) {
    let braced = |open: char, close: char| rest[1..].starts_with(open).then(|| rest.find(close).map_or(rest.len(), |end| end + 1));
    let special = usize::from(rest[1..].starts_with(['@', '<', '^', '?', '*', '#', '!']));
    let simple = 1 + name_len(&rest[1..]).max(special);

    match braced('{', '}').or_else(|| braced('(', ')')) {
        Some(length) => (length, Some("variable.parameter")),
        None if simple > 1 => (simple, Some("variable.parameter")),
        None => (1, None),
    }
}

fn number_len(rest: &str) -> usize {
    rest.char_indices().find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%'))).map_or(rest.len(), |(index, _)| index)
}

/// A bare word: a keyword, a type, a constant of the language, or a
/// function when a parenthesis follows it at once.
fn word(lang: &Lang, rest: &str) -> (usize, Option<&'static str>) {
    let length = name_len(rest);
    let word = &rest[..length];
    let has = |words: &[&str]| words.iter().any(|known| if lang.ignore_case { known.eq_ignore_ascii_case(word) } else { *known == word });
    let scope = match () {
        _ if has(lang.constants) => Some("constant"),
        _ if has(lang.keywords) => Some("keyword"),
        _ if has(lang.types) => Some("type.builtin"),
        _ if rest[length..].starts_with('(') => Some("function"),
        _ => None,
    };
    (length, scope)
}

fn tag_name_len(text: &str) -> usize {
    text.char_indices().find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))).map_or(text.len(), |(index, _)| index)
}

/// A token of XML or HTML: a comment, a tag name after `<`, an
/// attribute name before `=`, a quoted value, or an `&entity;`.
fn markup_token(lang: &Lang, rest: &str) -> (usize, Option<&'static str>) {
    let first = rest.chars().next().unwrap_or(' ');

    match first {
        '<' if rest.starts_with("<!--") => (block_len(lang, rest), Some("comment")),
        '<' => {
            let marks = rest[1..].chars().take_while(|c| matches!(c, '/' | '?' | '!')).count();
            (1 + marks + tag_name_len(&rest[1 + marks..]), Some("keyword"))
        }
        '"' | '\'' => (quoted_len(rest, first), Some("string")),
        '&' => match rest.find(';') {
            Some(end) if end < 12 && !rest[..end].contains(' ') => (end + 1, Some("constant")),
            _ => (1, None),
        },
        '/' | '?' if rest[1..].starts_with('>') => (2, Some("keyword")),
        '>' => (1, Some("keyword")),
        _ if first.is_alphabetic() => {
            let length = tag_name_len(rest);
            (length, rest[length..].trim_start().starts_with('=').then_some("property"))
        }
        _ => (first.len_utf8(), None),
    }
}

/// `[section]` and the key of `key = value` or `key: value`; returns
/// where the value starts.
fn ini_start(lang: &Lang, line: &str, at: usize, spans: &mut Vec<LexSpan>) -> usize {
    let start = at + (line[at..].len() - line[at..].trim_start().len());
    let rest = &line[start..];

    if rest.starts_with('[') && rest.trim_end().ends_with(']') {
        spans.push(LexSpan { range: start..start + rest.trim_end().len(), scope: "namespace" });
        return line.len();
    }

    match rest.find(['=', ':']) {
        Some(assign) if !comment_at(lang, line, start) && !rest[..assign].trim().is_empty() => {
            spans.push(LexSpan { range: start..start + rest[..assign].trim_end().len(), scope: "property" });
            start + assign + 1
        }
        _ => start,
    }
}

const MAKE_DIRECTIVES: &[&str] =
    &["include", "-include", "ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "define", "endef", "export", "unexport", "override", "vpath"];

/// What a Makefile line starts with: a directive, a variable being
/// assigned, or the targets of a rule. Recipe lines start with a tab.
fn make_start(line: &str, at: usize, spans: &mut Vec<LexSpan>) -> usize {
    if line.starts_with('\t') || line.starts_with('#') || at > 0 {
        return at;
    }

    let first = line.split_whitespace().next().unwrap_or("");
    let assigns = |index: usize| ["=", ":=", "::="].iter().any(|mark| line[index..].starts_with(mark));

    match line.find(['=', ':']) {
        _ if MAKE_DIRECTIVES.contains(&first) => {
            let start = line.len() - line.trim_start().len();
            spans.push(LexSpan { range: start..start + first.len(), scope: "keyword" });
            start + first.len()
        }
        Some(index) if assigns(index) => {
            let name = line[..index].trim_end_matches(['?', '+', '!', ' ']);
            spans.push(LexSpan { range: 0..name.len(), scope: "property" });
            index + 1
        }
        Some(index) if !line[..index].trim().is_empty() => {
            spans.push(LexSpan { range: 0..index, scope: "function" });
            index + 1
        }
        _ => at,
    }
}

/// A selector (a line that opens a block or goes on with a comma), an
/// `@rule`, or the property of `property: value`; returns where the
/// value starts.
fn css_start(line: &str, at: usize, spans: &mut Vec<LexSpan>) -> usize {
    let start = at + (line[at..].len() - line[at..].trim_start().len());
    let rest = line[start..].trim_end();
    let name = rest.find([':', '{', ' ']).unwrap_or(rest.len());
    let is_property = rest[name..].starts_with(':') && name > 0 && rest[..name].chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '$'));

    let (length, scope, skip) = match () {
        _ if rest.starts_with('@') => (name, "keyword", 0),
        _ if (rest.ends_with('{') || rest.ends_with(',')) && !rest.starts_with("/*") => (rest.trim_end_matches(['{', ',']).trim_end().len(), "function", 0),
        _ if is_property => (name, "property", 1),
        _ => return start,
    };
    spans.push(LexSpan { range: start..start + length, scope });
    start + length + skip
}

/// A whole line of a patch, by what it starts with.
fn diff_line(line: &str) -> Vec<LexSpan> {
    let header = ["diff ", "index ", "+++", "---"].iter().any(|start| line.starts_with(start));
    let scope = match line.chars().next() {
        _ if header => Some("comment"),
        Some('+') => Some("string"),
        Some('-') => Some("keyword"),
        Some('@') => Some("function"),
        _ => None,
    };
    scope.map(|scope| LexSpan { range: 0..line.len(), scope }).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts<'a>(file: &str, line: &'a str) -> Vec<(&'a str, &'static str)> {
        let name = file.to_ascii_lowercase();
        let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
        let lang = lang(lang_for(&name, extension).unwrap_or_else(|| panic!("no language for {file}")));
        lex_generic(lang, line, false).into_iter().map(|span| (&line[span.range], span.scope)).collect()
    }

    #[test]
    fn files_are_recognised_by_name_and_by_extension() {
        let name_of = |file: &str| {
            let extension = file.rsplit_once('.').map_or("", |(_, extension)| extension);
            lang_for(file, extension).map(|index| lang(index).name)
        };
        let named = [
            ("makefile", "makefile"),
            ("dockerfile.dev", "dockerfile"),
            (".env.local", "ini"),
            ("cmakelists.txt", "cmake"),
            ("a.tsx", "typescript"),
            ("pom.xml", "xml"),
            (".gitignore", "ignore"),
            ("main.dart", "dart"),
            ("app.vue", "vue"),
            ("lib.hs", "haskell"),
        ];

        for (file, expected) in named {
            assert_eq!(name_of(file), Some(expected), "{file}");
        }

        assert_eq!((name_of("notes.txt"), name_of("readme")), (None, None));
        let mut extensions: Vec<&str> = all().flat_map(|lang| lang.extensions.iter().copied()).collect();
        let count = extensions.len();
        extensions.sort_unstable();
        extensions.dedup();
        assert_eq!(extensions.len(), count, "an extension belongs to one language");
        assert!(all().count() < u8::MAX as usize);
    }

    #[test]
    fn programming_languages_share_one_reader() {
        let python = parts("a.py", "def area(r: float) -> float:  # circle");
        assert_eq!(python, [("def", "keyword"), ("area", "function"), ("float", "type.builtin"), ("float", "type.builtin"), ("# circle", "comment")]);
        assert_eq!(parts("a.py", "@cache")[0], ("@cache", "attribute"));
        assert_eq!(parts("a.py", "x = None if a#b else 'it\\'s'"), [("None", "constant"), ("if", "keyword"), ("else", "keyword"), ("'it\\'s'", "string")]);
        let script = parts("a.ts", "const url = `http://x`; // note /* y */");
        assert_eq!(script, [("const", "keyword"), ("`http://x`", "string"), ("// note /* y */", "comment")]);
        let java = parts("a.java", "int n = 0x1F; /* a */ run();");
        assert_eq!(java, [("int", "type.builtin"), ("0x1F", "number"), ("/* a */", "comment"), ("run", "function")]);
        assert_eq!(parts("run.sh", "if [ -f \"$HOME/x\" ]; then echo ${A} $1; fi")[..2], [("if", "keyword"), ("\"$HOME/x\"", "string")]);
        let shell = parts("a.ps1", "ForEach ($x in $list) { } # all");
        assert_eq!(shell[..3], [("ForEach", "keyword"), ("$x", "variable.parameter"), ("in", "keyword")]);
        assert_eq!(parts("a.bat", "REM setup"), [("REM setup", "comment")]);
        assert_eq!(parts("a.bat", "echo rem x"), [("echo", "keyword")]);
        assert_eq!(parts("Dockerfile", "FROM rust:1 AS build"), [("FROM", "keyword"), ("1", "number"), ("AS", "keyword")]);
        let java = lang(lang_for("a.java", "java").unwrap());
        let inside: Vec<_> = lex_generic(java, "end */ int x;", true).into_iter().map(|span| (span.range, span.scope)).collect();
        assert_eq!(inside, [(0..6, "comment"), (7..10, "type.builtin")]);
    }

    #[test]
    fn languages_with_other_comments_and_cases() {
        let haskell = parts("a.hs", "area :: Double -- r' {- x -}");
        assert_eq!(haskell, [("Double", "type.builtin"), ("-- r' {- x -}", "comment")]);
        assert_eq!(parts("a.ml", "let f = (* a *) fun x -> x"), [("let", "keyword"), ("(* a *)", "comment"), ("fun", "keyword")]);
        assert_eq!(parts("a.exs", "def run(x), do: nil # all")[..2], [("def", "keyword"), ("run", "function")]);
        assert_eq!(parts("a.f90", "PROGRAM main ! starts"), [("PROGRAM", "keyword"), ("! starts", "comment")]);
        assert_eq!(parts("a.pas", "Begin { x } s := 'a'; end."), [("Begin", "keyword"), ("{ x }", "comment"), ("'a'", "string"), ("end", "keyword")]);
        assert_eq!(parts("a.dart", "@override Widget build()"), [("@override", "attribute"), ("build", "function")]);
    }

    #[test]
    fn markup_has_tags_attributes_values_and_entities() {
        let xml = parts("a.xml", "<a:item id=\"1\" on>x &amp; y</a:item> <!-- n --> <br/>");
        let expected = [
            ("<a:item", "keyword"),
            ("id", "property"),
            ("\"1\"", "string"),
            (">", "keyword"),
            ("&amp;", "constant"),
            ("</a:item", "keyword"),
            (">", "keyword"),
            ("<!-- n -->", "comment"),
            ("<br", "keyword"),
            ("/>", "keyword"),
        ];
        assert_eq!(xml, expected);
    }

    #[test]
    fn data_style_and_build_files_have_their_own_parts() {
        assert_eq!(parts("a.ini", "[core]"), [("[core]", "namespace")]);
        assert_eq!(parts(".env", "PORT = 8080 # web"), [("PORT", "property"), ("8080", "number"), ("# web", "comment")]);
        assert_eq!(parts("a.properties", "; note = x"), [("; note = x", "comment")]);
        assert_eq!(parts("a.css", "  .card > a:hover {"), [(".card > a:hover", "function")]);
        let rule = parts("a.css", "  margin: 0 auto 4px; /* gap */");
        assert_eq!(rule, [("margin", "property"), ("0", "number"), ("4px", "number"), ("/* gap */", "comment")]);
        assert_eq!(parts("a.css", "@media (min-width: 600px) {")[0], ("@media", "keyword"));
        assert_eq!(parts("Makefile", "CC ?= gcc"), [("CC", "property")]);
        assert_eq!(parts("Makefile", "build: main.o $(OBJS)"), [("build", "function"), ("$(OBJS)", "variable.parameter")]);
        let recipe = parts("Makefile", "\t$(CC) -o $@ $^ # link");
        assert_eq!(recipe, [("$(CC)", "variable.parameter"), ("$@", "variable.parameter"), ("$^", "variable.parameter"), ("# link", "comment")]);
        assert_eq!(parts("Makefile", "ifeq ($(OS),Windows_NT)")[0], ("ifeq", "keyword"));
        assert_eq!(parts("a.diff", "+added"), [("+added", "string")]);
        let scopes = (parts("a.diff", "-gone")[0].1, parts("a.diff", "@@ -1 +1 @@")[0].1, parts("a.diff", "--- a/x")[0].1);
        assert_eq!(scopes, ("keyword", "function", "comment"));
    }
}
