use aide_text::{Edit, Rope, RopeExt};
use aide_workspace::EditorSettings;

/// Edits applied right before saving: trailing whitespace and final newline.
pub fn cleanup_edits(rope: &Rope, settings: &EditorSettings) -> Vec<Edit> {
    let mut edits = Vec::new();

    if settings.trim_trailing_whitespace {
        for line in 0..rope.line_count() {
            let end = rope.line_end(line);
            let trimmed = trimmed_end(rope, line);

            if trimmed < end {
                edits.push(Edit::delete(trimmed, end));
            }
        }
    }

    let len = rope.len_chars();
    let needs_newline = settings.insert_final_newline && len > 0 && rope.char(len - 1) != '\n';

    if needs_newline {
        edits.push(Edit::insert(len, "\n"));
    }

    edits
}

fn trimmed_end(rope: &Rope, line: usize) -> usize {
    let start = rope.line_start(line);
    let mut end = rope.line_end(line);

    while end > start && matches!(rope.char(end - 1), ' ' | '\t') {
        end -= 1;
    }

    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_text::Transaction;

    fn cleaned(text: &str, settings: &EditorSettings) -> String {
        let mut rope = Rope::from_str(text);
        Transaction::new(cleanup_edits(&rope, settings)).unwrap().apply(&mut rope).unwrap();
        rope.to_string()
    }

    #[test]
    fn trims_and_adds_final_newline() {
        let settings = EditorSettings { trim_trailing_whitespace: true, ..EditorSettings::default() };
        assert_eq!(cleaned("a  \n\tb\t\nc", &settings), "a\n\tb\nc\n");
        assert_eq!(cleaned("", &settings), "");
    }

    #[test]
    fn respects_disabled_settings() {
        let settings = EditorSettings { insert_final_newline: false, ..EditorSettings::default() };
        assert_eq!(cleaned("a  \nb", &settings), "a  \nb");
    }
}
