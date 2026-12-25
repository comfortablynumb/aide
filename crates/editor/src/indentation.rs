//! Writing the indentation of a whole file with tabs or with spaces.

use crate::display::visual_column;
use aide_text::{movement, Edit, Rope, RopeExt};
use aide_workspace::{Indent, IndentStyle};

/// The edits that write the white space before the text of every line in
/// `style`; what is in view stays where it is.
pub fn convert_indent(rope: &Rope, style: IndentStyle, width: usize) -> Vec<Edit> {
    let indent = Indent { style, width: width.max(1) };
    let edit = |line: usize| {
        let start = rope.line_start(line);
        let length = movement::first_non_blank(rope, line) - start;
        let old = rope.line_prefix(line, length);
        let new = indent.fill(visual_column(&old, length, indent.width));
        (old != new).then(|| Edit::new(start, start + length, new))
    };
    (0..rope.line_count()).filter_map(edit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_text::Transaction;

    fn converted(text: &str, style: IndentStyle) -> String {
        let mut rope = Rope::from_str(text);
        Transaction::new(convert_indent(&rope, style, 4)).unwrap().apply(&mut rope).unwrap();
        rope.to_string()
    }

    #[test]
    fn only_the_white_space_before_the_text_changes() {
        let (tabs, spaces) = ("a\n\tb\tc\n\t\t d\n", "a\n    b\tc\n         d\n");
        assert_eq!(converted(tabs, IndentStyle::Spaces), spaces);
        assert_eq!(converted(spaces, IndentStyle::Tabs), tabs);
        assert!(convert_indent(&Rope::from_str(tabs), IndentStyle::Tabs, 4).is_empty());
    }
}
