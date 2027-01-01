//! Highlighting for data files, from the characters of a line alone: no
//! grammar, no syntax tree, no language server. It covers JSON, TOML and
//! YAML: keys, strings, numbers, constants and comments. SQL is coloured
//! the same way, by `sql.rs`.

use crate::sql::{lex_sql_line, SqlDialect};
use std::ops::Range;

/// A file format coloured line by line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lexical {
    Json,
    Toml,
    Yaml,
    Sql(SqlDialect),
    /// One of the languages of `langs.rs`, by its place in the table.
    Other(u8),
}

/// A part of a line with a highlight scope of the theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexSpan {
    pub range: Range<usize>,
    pub scope: &'static str,
}

/// What tells the formats apart.
struct Rules {
    comment: &'static str,
    quotes: &'static str,
    /// The character between a key and its value.
    assign: char,
    /// Whether the assignment needs a space or the end of the line after
    /// it, as the colon of YAML does.
    spaced: bool,
    constants: &'static [&'static str],
}

const JSON: &[&str] = &["json", "jsonc", "json5", "geojson", "webmanifest"];
const SQL: &[&str] = &["sql", "ddl", "dml", "pgsql", "psql", "mysql", "sqlite", "tsql"];

/// Extensions of the files of the language called `name`; none for a name
/// that is not known here.
pub fn extensions_of(name: &str) -> &'static [&'static str] {
    match name {
        "json" => JSON,
        "toml" => &["toml"],
        "yaml" => &["yaml", "yml"],
        "sql" => SQL,
        _ => crate::generic::extensions_of(name),
    }
}

impl Lexical {
    /// The format of the file at `path`, by its extension.
    pub fn for_path(path: &str) -> Option<Self> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
        let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);

        match extension {
            _ if JSON.contains(&extension) => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            _ if SQL.contains(&extension) => Some(Self::Sql(SqlDialect::for_extension(extension).unwrap_or_default())),
            _ if name == "cargo.lock" => Some(Self::Toml),
            _ => crate::generic::lang_for(&name, extension).map(Self::Other),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Sql(_) => "sql",
            Self::Other(index) => crate::generic::lang(index).name,
        }
    }

    /// What opens and closes a comment that can span lines.
    pub fn block_comment(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Sql(_) => Some(("/*", "*/")),
            Self::Other(index) => crate::generic::lang(index).block,
            Self::Json | Self::Toml | Self::Yaml => None,
        }
    }

    /// The dialect of an SQL file.
    pub fn sql_dialect(self) -> Option<SqlDialect> {
        match self {
            Self::Sql(dialect) => Some(dialect),
            _ => None,
        }
    }

    fn rules(self) -> Rules {
        match self {
            Self::Json => Rules { comment: "//", quotes: "\"", assign: ':', spaced: false, constants: &["true", "false", "null"] },
            Self::Toml => Rules { comment: "#", quotes: "\"'", assign: '=', spaced: false, constants: &["true", "false", "inf", "nan"] },
            Self::Yaml | Self::Sql(_) | Self::Other(_) => {
                Rules { comment: "#", quotes: "\"'", assign: ':', spaced: true, constants: &["true", "false", "null", "yes", "no", "on", "off", "~"] }
            }
        }
    }
}

/// The coloured parts of `line`, in order and without overlaps.
/// `in_comment` tells that the line starts inside a comment that an
/// earlier line opened, which only SQL has.
pub fn lex_line(kind: Lexical, line: &str, in_comment: bool) -> Vec<LexSpan> {
    match kind {
        Lexical::Sql(dialect) => return lex_sql_line(dialect, line, in_comment),
        Lexical::Other(index) => return crate::generic::lex_generic(crate::generic::lang(index), line, in_comment),
        Lexical::Json | Lexical::Toml | Lexical::Yaml => {}
    }

    let rules = kind.rules();
    let mut spans = Vec::new();
    let mut at = line.len() - line.trim_start().len();

    if let Some(end) = table_header(kind, line, at) {
        spans.push(LexSpan { range: at..end, scope: "namespace" });
        at = end;
    }

    while at < line.len() {
        let rest = &line[at..];
        let first = rest.chars().next().unwrap_or(' ');

        let apart = line[..at].chars().next_back().is_none_or(char::is_whitespace);

        let end = if apart && rest.starts_with(rules.comment) {
            spans.push(LexSpan { range: at..line.len(), scope: "comment" });
            line.len()
        } else if rules.quotes.contains(first) {
            let end = at + quoted_len(rest, first);
            spans.push(LexSpan { range: at..end, scope: if is_key(&rules, &line[end..]) { "property" } else { "string" } });
            end
        } else if is_word_char(first) {
            let end = at + word_len(rest);
            spans.extend(word_scope(&rules, &line[at..end], &line[end..]).map(|scope| LexSpan { range: at..end, scope }));
            end
        } else {
            at + first.len_utf8()
        };
        at = end;
    }

    spans
}

/// Bytes of the string that starts `text` with `quote`, its closing quote
/// included; the whole text when it does not close on this line.
fn quoted_len(text: &str, quote: char) -> usize {
    let mut escaped = false;

    for (index, c) in text.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' if quote == '"' => escaped = true,
            c if c == quote => return index + c.len_utf8(),
            _ => {}
        }
    }

    text.len()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '+' | '.' | '~' | '$' | '/' | '@' | '*' | '&' | '!' | '%' | '<' | '>' | '|')
}

/// End of the TOML table header (`[package]`, `[[bin]]`) that starts at
/// `at`: brackets around names, which a row of an array is not.
fn table_header(kind: Lexical, line: &str, at: usize) -> Option<usize> {
    let rest = &line[at..];
    let close = rest.rfind(']')?;
    let named = !rest[..close].contains([',', '"', '\'', '=']);
    (kind == Lexical::Toml && rest.starts_with('[') && named).then_some(at + close + 1)
}

/// Bytes of the bare word that starts `text`. A colon belongs to the
/// word unless a space or the end of the line follows (`http://x`).
fn word_len(text: &str) -> usize {
    let mut chars = text.char_indices().peekable();

    while let Some((index, c)) = chars.next() {
        let inner_colon = c == ':' && chars.peek().is_some_and(|(_, next)| !next.is_whitespace());

        if !is_word_char(c) && !inner_colon {
            return index;
        }
    }

    text.len()
}

/// Whether what follows a name makes it a key: the assignment character.
fn is_key(rules: &Rules, after: &str) -> bool {
    let mut chars = after.trim_start().chars();
    chars.next() == Some(rules.assign) && (!rules.spaced || chars.next().is_none_or(char::is_whitespace))
}

fn word_scope(rules: &Rules, word: &str, after: &str) -> Option<&'static str> {
    let bare = word.trim_start_matches(['-', '+']);

    match () {
        _ if is_key(rules, after) => Some("property"),
        _ if rules.constants.contains(&word.to_ascii_lowercase().as_str()) => Some("constant"),
        _ if bare.starts_with(|c: char| c.is_ascii_digit()) && bare.chars().all(|c| c.is_ascii_hexdigit() || "._+-xXoOTZ:".contains(c)) => Some("number"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(kind: Lexical, line: &str) -> Vec<(&str, &'static str)> {
        lex_line(kind, line, false).into_iter().map(|span| (&line[span.range], span.scope)).collect()
    }

    #[test]
    fn the_format_comes_from_the_file_name() {
        assert_eq!(Lexical::for_path("/w/package.JSON"), Some(Lexical::Json));
        assert_eq!(Lexical::for_path("C:\\w\\Cargo.toml").map(Lexical::name), Some("toml"));
        assert_eq!(Lexical::for_path("/w/.github/workflows/ci.yml"), Some(Lexical::Yaml));
        assert_eq!(Lexical::for_path("/w/Cargo.lock"), Some(Lexical::Toml));
        assert_eq!(Lexical::for_path("/w/main.rs"), None);
        assert_eq!(Lexical::for_path("/w/json"), None);
    }

    #[test]
    fn json_keys_strings_numbers_and_constants_are_told_apart() {
        let line = r#"  "name": "a \"b\"", "n": -1.5e3, "ok": true, "none": null, "list": [1, "x"] // note"#;
        let expected = [
            ("\"name\"", "property"),
            (r#""a \"b\"""#, "string"),
            ("\"n\"", "property"),
            ("-1.5e3", "number"),
            ("\"ok\"", "property"),
            ("true", "constant"),
            ("\"none\"", "property"),
            ("null", "constant"),
            ("\"list\"", "property"),
            ("1", "number"),
            ("\"x\"", "string"),
            ("// note", "comment"),
        ];
        assert_eq!(parts(Lexical::Json, line), expected);
        assert_eq!(parts(Lexical::Json, r#""url": "http://x/#y""#), [("\"url\"", "property"), ("\"http://x/#y\"", "string")]);
        assert_eq!(parts(Lexical::Json, r#""open"#), [("\"open", "string")], "a string that does not close");
        assert_eq!(parts(Lexical::Json, "{}"), []);
        assert_eq!(parts(Lexical::Json, r#"{"a":1,"b":[true]}"#), [("\"a\"", "property"), ("1", "number"), ("\"b\"", "property"), ("true", "constant")]);
    }

    #[test]
    fn toml_tables_keys_and_values() {
        assert_eq!(parts(Lexical::Toml, "[workspace.package] # all"), [("[workspace.package]", "namespace"), ("# all", "comment")]);
        assert_eq!(parts(Lexical::Toml, "version = \"0.2.1\""), [("version", "property"), ("\"0.2.1\"", "string")]);
        assert_eq!(parts(Lexical::Toml, "opt-level = 3"), [("opt-level", "property"), ("3", "number")]);
        assert_eq!(parts(Lexical::Toml, "[[bin]]"), [("[[bin]]", "namespace")]);
        assert_eq!(parts(Lexical::Toml, "  [\"a\", 2],"), [("\"a\"", "string"), ("2", "number")], "a row of an array is no table");
        assert_eq!(parts(Lexical::Toml, "lto = true"), [("lto", "property"), ("true", "constant")]);
        assert_eq!(parts(Lexical::Toml, "path = 'C:\\x'"), [("path", "property"), ("'C:\\x'", "string")], "no escapes between single quotes");
        assert_eq!(parts(Lexical::Toml, "when = 2026-12-21T03:00:00Z"), [("when", "property"), ("2026-12-21T03:00:00Z", "number")]);
    }

    #[test]
    fn yaml_keys_values_and_lists() {
        assert_eq!(parts(Lexical::Yaml, "name: CI # runs"), [("name", "property"), ("# runs", "comment")]);
        assert_eq!(parts(Lexical::Yaml, "  - uses: actions/checkout@v4"), [("uses", "property")]);
        assert_eq!(parts(Lexical::Yaml, "  retries: 3"), [("retries", "property"), ("3", "number")]);
        assert_eq!(parts(Lexical::Yaml, "  url: http://example.com:80/x"), [("url", "property")], "a colon inside a value is no key");
        assert_eq!(parts(Lexical::Yaml, "  \"on\": yes"), [("\"on\"", "property"), ("yes", "constant")]);
        assert_eq!(parts(Lexical::Yaml, "  run: echo \"hi\""), [("run", "property"), ("\"hi\"", "string")]);
        assert_eq!(parts(Lexical::Yaml, "  tag: a#b"), [("tag", "property")], "a comment starts after a space");
        assert_eq!(parts(Lexical::Yaml, "ñandú: sí"), [("ñandú", "property")]);
    }
}
