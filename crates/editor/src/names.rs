//! The name under the mouse: what a language server can be asked about.

use crate::display::scoped_parts;
use crate::document::Document;
use aide_text::{is_word_char, RopeExt};
use std::ops::Range;

/// Words of a line whose strings name files or packages.
const IMPORTS: [&str; 5] = ["import ", "export ", "require(", "require ", "from "];

/// The name at `byte` of a line without a syntax tree: a word of the
/// code, or what an import names.
fn name_in_line(text: &str, byte: usize, scopes: &[(Range<usize>, &str)]) -> Option<Range<usize>> {
    let scope = scopes.iter().find(|(range, _)| range.contains(&byte));

    match scope {
        Some((range, "string")) if IMPORTS.iter().any(|word| text.contains(word)) => {
            let inner = text[range.clone()].trim_matches(['"', '\'', '`']);
            let start = range.start + text[range.clone()].find(inner)?;
            return (!inner.is_empty()).then(|| start..start + inner.len());
        }
        Some((_, "string" | "comment" | "keyword" | "constant" | "number" | "operator")) => return None,
        _ => {}
    }

    let start = text[..byte].char_indices().rev().take_while(|(_, c)| is_word_char(*c)).last().map_or(byte, |(at, _)| at);
    let end = text[byte..].char_indices().find(|(_, c)| !is_word_char(*c)).map_or(text.len(), |(at, _)| byte + at);
    (end > byte && !text[start..end].starts_with(|c: char| c.is_ascii_digit())).then_some(start..end)
}

impl Document {
    /// The name at `offset` that can be asked for its definition: an
    /// identifier or the path of an include or import, in characters.
    pub fn name_at(&self, offset: usize) -> Option<Range<usize>> {
        let rope = self.rope();

        if let Some(tree) = self.tree() {
            let bytes = aide_syntax::name_at(tree, rope.char_to_byte(offset))?;
            return (bytes.end <= rope.len_bytes()).then(|| rope.byte_to_char(bytes.start)..rope.byte_to_char(bytes.end));
        }

        let point = rope.offset_to_point(offset);
        let (text, start) = (rope.line_text(point.line), rope.line_start(point.line));
        let byte = text.char_indices().nth(point.column)?.0;
        let found = name_in_line(&text, byte, &scoped_parts(self, point.line, &text))?;
        let column = |byte: usize| start + text[..byte].chars().count();
        Some(column(found.start)..column(found.end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::DocumentConfig;

    fn named(file: &str, line: &str, at: &str) -> Option<String> {
        let document = Document::new(&format!("\n{line}\n"), DocumentConfig { path: Some(file.to_string()), ..DocumentConfig::default() });
        let offset = 1 + line[..line.find(at).unwrap()].chars().count();
        document.name_at(offset).map(|range| document.rope().slice(range).to_string())
    }

    #[test]
    fn names_of_a_file_without_a_grammar() {
        let line = "    ñu = area(radius) if radius else None  # area 3";
        assert_eq!(named("/w/a.py", line, "rea(").as_deref(), Some("area"));
        assert_eq!(named("/w/a.py", line, "ñu").as_deref(), Some("ñu"));
        assert_eq!((named("/w/a.py", line, "if"), named("/w/a.py", line, "None"), named("/w/a.py", line, "area 3")), (None, None, None));
        assert_eq!((named("/w/a.py", line, " = "), named("/w/a.py", "x = 12", "12"), named("/w/a.py", "x = 'area'", "area")), (None, None, None));
    }

    #[test]
    fn an_import_names_a_file() {
        assert_eq!(named("/w/a.ts", "import { x } from './lib/util';", "util").as_deref(), Some("./lib/util"));
        assert_eq!(named("/w/a.js", "const fs = require(\"fs\")", "s\")").as_deref(), Some("fs"));
        assert_eq!(named("/w/notes.txt", "a word", "word").as_deref(), Some("word"));
    }
}
