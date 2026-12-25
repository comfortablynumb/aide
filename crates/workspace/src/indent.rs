//! How a file is indented: found from its text, or chosen for it.

use crate::language::IndentStyle;

/// How many lines are looked at.
const SAMPLE: usize = 2000;
/// What one step may be in spaces; other widths are text that is aligned.
const WIDTHS: [usize; 4] = [2, 3, 4, 8];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    pub style: IndentStyle,
    pub width: usize,
}

impl Indent {
    /// `4 spaces` or `Tabs`, for the status bar.
    pub fn label(self) -> String {
        match self.style {
            IndentStyle::Tabs => "Tabs".to_string(),
            IndentStyle::Spaces => format!("{} spaces", self.width),
        }
    }

    /// White space `columns` wide.
    pub fn fill(self, columns: usize) -> String {
        match self.style {
            IndentStyle::Spaces => " ".repeat(columns),
            IndentStyle::Tabs => "\t".repeat(columns / self.width.max(1)) + &" ".repeat(columns % self.width.max(1)),
        }
    }
}

/// The indentation most lines of `text` have; `None` when it has none.
/// The width of a tab is not in the text: `tab_width` says it.
pub fn detect_indent(text: &str, tab_width: usize) -> Option<Indent> {
    let (mut tabs, mut before, mut votes) = (0, 0, [0; WIDTHS.len()]);

    for line in text.lines().take(SAMPLE) {
        let rest = line.trim_start_matches(' ');

        // Empty lines and the ` *` of a comment say nothing.
        if rest.trim().is_empty() || rest.starts_with('*') {
            continue;
        }

        if line.starts_with('\t') {
            tabs += 1;
            continue;
        }

        let spaces = line.len() - rest.len();

        if let Some(index) = WIDTHS.iter().position(|width| spaces == before + width) {
            votes[index] += 1;
        }

        before = spaces;
    }

    let most = votes.iter().copied().max().unwrap_or(0);

    if tabs > votes.iter().sum::<usize>() {
        return Some(Indent { style: IndentStyle::Tabs, width: tab_width });
    }

    let index = votes.iter().position(|count| *count == most && most > 0)?;
    Some(Indent { style: IndentStyle::Spaces, width: WIDTHS[index] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Option<String> {
        detect_indent(text, 4).map(Indent::label)
    }

    #[test]
    fn the_step_most_lines_take_is_found() {
        assert_eq!(found("a:\n  b:\n    c: 1\n  d: 2\n").unwrap(), "2 spaces");
        assert_eq!(found("f() {\n    a;\n    if (b) {\n        c;\n    }\n}\n").unwrap(), "4 spaces");
        assert_eq!(found("f() {\n\ta;\n\n\tb;\n}\n").unwrap(), "Tabs");
        assert_eq!(found("one\ntwo\n\n"), None);
    }

    #[test]
    fn aligned_text_and_comments_do_not_count() {
        assert_eq!(found("/*\n * a\n * b\n */\nint f(int a,\n      int b);\n"), None);
        assert_eq!(found("f(\n        a) {\n    b;\n}\ng() {\n    c;\n}\nh() {\n    d;\n}\n").unwrap(), "4 spaces");
    }

    #[test]
    fn white_space_is_filled_in_the_style() {
        assert_eq!(Indent { style: IndentStyle::Tabs, width: 4 }.fill(9), "\t\t ");
        assert_eq!(Indent { style: IndentStyle::Spaces, width: 4 }.fill(3), "   ");
    }
}
