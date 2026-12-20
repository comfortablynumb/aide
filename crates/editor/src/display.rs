//! Converts buffer lines to what is drawn: tabs expanded, runs styled.

use crate::document::Document;
use aide_text::RopeExt;

/// A run of text with one highlight scope (`""` for plain text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledRun {
    pub text: String,
    pub scope: String,
}

/// One buffer line ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayLine {
    pub line: usize,
    pub runs: Vec<StyledRun>,
}

/// Visual column of char `column` in `text`, counting tabs as tab stops.
pub fn visual_column(text: &str, column: usize, tab_width: usize) -> usize {
    let mut visual = 0;

    for c in text.chars().take(column) {
        visual += char_width(c, visual, tab_width);
    }

    visual
}

/// Char column whose cell contains visual column `target` (clamped to the end).
pub fn offset_for_visual_column(text: &str, target: usize, tab_width: usize) -> usize {
    let mut visual = 0;

    for (index, c) in text.chars().enumerate() {
        let width = char_width(c, visual, tab_width);

        if target < visual + width.div_ceil(2).max(1) {
            return index;
        }

        visual += width;
    }

    text.chars().count()
}

/// Builds the styled, tab-expanded form of `line`.
pub fn display_line(document: &Document, line: usize) -> DisplayLine {
    display_line_prefix(document, line, usize::MAX)
}

/// Like [`display_line`] for the first `max_chars` characters only: what
/// a view scrolled to some column can show of a very long line.
pub fn display_line_prefix(document: &Document, line: usize, max_chars: usize) -> DisplayLine {
    let rope = document.rope();
    let text = rope.line_prefix(line, max_chars);
    let line_byte = rope.line_to_byte(line);
    let spans = document.highlights(line_byte..line_byte + text.len());
    let tab_width = document.settings.indent_width.max(1);
    let mut builder = RunBuilder { runs: Vec::new(), visual: 0, tab_width };
    let mut cursor = 0;

    for span in spans {
        let start = span.byte_range.start.saturating_sub(line_byte).min(text.len());
        let end = span.byte_range.end.saturating_sub(line_byte).min(text.len());

        if start < cursor || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }

        builder.push(&text[cursor..start], "");
        builder.push(&text[start..end], document.scope_name(span.scope));
        cursor = end;
    }

    builder.push(&text[cursor..], "");
    DisplayLine { line, runs: builder.runs }
}

struct RunBuilder {
    runs: Vec<StyledRun>,
    visual: usize,
    tab_width: usize,
}

impl RunBuilder {
    fn push(&mut self, text: &str, scope: &str) {
        if text.is_empty() {
            return;
        }

        let mut expanded = String::with_capacity(text.len());

        for c in text.chars() {
            let width = char_width(c, self.visual, self.tab_width);

            if c == '\t' {
                expanded.extend(std::iter::repeat_n(' ', width));
            } else {
                expanded.push(c);
            }

            self.visual += width;
        }

        self.runs.push(StyledRun { text: expanded, scope: scope.to_string() });
    }
}

fn char_width(c: char, visual: usize, tab_width: usize) -> usize {
    if c == '\t' {
        return tab_width - visual % tab_width;
    }

    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::DocumentConfig;

    #[test]
    fn tabs_advance_to_tab_stops() {
        assert_eq!(visual_column("\tab", 1, 4), 4);
        assert_eq!(visual_column("a\tb", 2, 4), 4);
        assert_eq!(visual_column("abc", 9, 4), 3);
    }

    #[test]
    fn maps_visual_columns_back_to_chars() {
        assert_eq!(offset_for_visual_column("\tab", 0, 4), 0);
        assert_eq!(offset_for_visual_column("\tab", 3, 4), 1);
        assert_eq!(offset_for_visual_column("\tab", 5, 4), 2);
        assert_eq!(offset_for_visual_column("ab", 40, 4), 2);
    }

    #[test]
    fn plain_document_yields_one_expanded_run() {
        let document = Document::new("\tx = 1\nnext", DocumentConfig::default());
        let line = display_line(&document, 0);
        assert_eq!(line.runs, vec![StyledRun { text: "    x = 1".into(), scope: String::new() }]);
    }
}
