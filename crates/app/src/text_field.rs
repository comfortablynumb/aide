//! A field of text to type in, as in prompts, forms and tool windows:
//! the text with a caret and a selection, and the keys that edit it.

use crate::services::Clipboard;
use aide_ui::{Key, KeyPress};
use std::ops::{Deref, Range};

/// Whether Option moves by words, as on a Mac; elsewhere Alt is for the
/// shortcuts of the window.
const ALT_WORDS: bool = cfg!(target_os = "macos");

/// What a key did to a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKey {
    /// The key is not for the field.
    Ignored,
    /// The caret or the selection moved, or text was copied.
    Moved,
    /// The text is another one.
    Changed,
}

/// The text of a field. Offsets are in bytes, at character boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextField {
    text: String,
    caret: usize,
    /// The end of the selection the caret is not at.
    anchor: usize,
}

impl Deref for TextField {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for TextField {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl From<String> for TextField {
    /// The caret starts after the text.
    fn from(text: String) -> Self {
        Self { caret: text.len(), anchor: text.len(), text }
    }
}

impl From<&str> for TextField {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl PartialEq<&str> for TextField {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

fn moves_words(press: &KeyPress) -> bool {
    press.modifiers.ctrl || (ALT_WORDS && press.modifiers.alt)
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl TextField {
    /// A field whose text is selected: typing replaces it.
    pub fn selected(text: String) -> Self {
        Self { anchor: 0, ..text.into() }
    }

    /// Holds `text` with the first `end` bytes selected, such as a file
    /// name without its extension: typing replaces that part.
    pub fn selected_to(text: String, end: usize) -> Self {
        Self { caret: end, anchor: 0, text }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Takes the text out, leaving the field empty.
    pub fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    /// Puts `text` in place of the selection.
    pub fn insert(&mut self, text: &str) {
        let range = self.selection();
        self.text.replace_range(range.clone(), text);
        self.caret = range.start + text.len();
        self.anchor = self.caret;
    }

    /// Moves the caret, keeping the other end of the selection where it
    /// is when `extend` is set.
    pub fn place(&mut self, offset: usize, extend: bool) {
        self.caret = offset.min(self.text.len());

        while !self.text.is_char_boundary(self.caret) {
            self.caret -= 1;
        }

        if !extend {
            self.anchor = self.caret;
        }
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    /// Selects the word around `offset`, or the character there.
    pub fn select_word(&mut self, offset: usize) {
        self.place(offset, false);
        let start = self.text[..self.caret].trim_end_matches(is_word).len();
        let after = &self.text[self.caret..];
        let end = self.caret + after.len() - after.trim_start_matches(is_word).len();
        let next = after.chars().next().map_or(0, char::len_utf8);
        (self.anchor, self.caret) = if start == end { (self.caret, self.caret + next) } else { (start, end) };
    }

    fn left(&self, by_word: bool) -> usize {
        let before = &self.text[..self.caret];

        match by_word {
            true => before.trim_end_matches(|c| !is_word(c)).trim_end_matches(is_word).len(),
            false => self.caret - before.chars().next_back().map_or(0, char::len_utf8),
        }
    }

    fn right(&self, by_word: bool) -> usize {
        let after = &self.text[self.caret..];

        match by_word {
            true => self.text.len() - after.trim_start_matches(is_word).trim_start_matches(|c| !is_word(c)).len(),
            false => self.caret + after.chars().next().map_or(0, char::len_utf8),
        }
    }

    /// Start or end of the line the caret is on.
    fn line_edge(&self, end: bool) -> usize {
        match end {
            true => self.text[self.caret..].find('\n').map_or(self.text.len(), |at| self.caret + at),
            false => self.text[..self.caret].rfind('\n').map_or(0, |at| at + 1),
        }
    }

    /// The caret's place one line up or down; `None` at the first or
    /// last line.
    fn other_line(&self, down: bool) -> Option<usize> {
        let start = self.line_edge(false);
        let column = self.text[start..self.caret].chars().count();
        let line = match down {
            true => self.line_edge(true) + 1,
            false => self.text[..start.checked_sub(1)?].rfind('\n').map_or(0, |at| at + 1),
        };
        let text = self.text.get(line..).filter(|_| line <= self.text.len())?;
        let end = text.find('\n').unwrap_or(text.len());
        Some(line + text[..end].char_indices().nth(column).map_or(end, |(at, _)| at))
    }

    /// Where a movement key takes the caret.
    fn target(&self, press: &KeyPress) -> Option<usize> {
        let by_word = moves_words(press);
        let (range, bare) = (self.selection(), !press.modifiers.shift && !by_word);

        match press.key {
            // Without Shift the arrows leave a selection at its end.
            Key::Left if bare && !range.is_empty() => Some(range.start),
            Key::Right if bare && !range.is_empty() => Some(range.end),
            Key::Left => Some(self.left(by_word)),
            Key::Right => Some(self.right(by_word)),
            Key::Home => Some(self.line_edge(false)),
            Key::End => Some(self.line_edge(true)),
            Key::Up => self.other_line(false),
            Key::Down => self.other_line(true),
            _ => None,
        }
    }

    /// Erases the selection, or the character before the caret.
    pub fn backspace(&mut self) -> FieldKey {
        self.erase(self.left(false))
    }

    fn erase(&mut self, to: usize) -> FieldKey {
        if self.selection().is_empty() {
            self.anchor = to;
        }

        if self.selection().is_empty() {
            return FieldKey::Moved;
        }

        self.insert("");
        FieldKey::Changed
    }

    /// Select all, copy, cut and paste.
    fn clipboard_key(&mut self, press: &KeyPress, clipboard: &mut dyn Clipboard) -> FieldKey {
        let chosen = self.text[self.selection()].to_string();
        let (ctrl, shift) = (press.modifiers.ctrl || press.modifiers.meta, press.modifiers.shift);

        match press.key {
            Key::Char('a') if ctrl => self.select_all(),
            Key::Char('c') | Key::Insert if ctrl => {
                if !chosen.is_empty() {
                    clipboard.set(&chosen);
                }
            }
            Key::Char('x') if ctrl => {
                if !chosen.is_empty() {
                    clipboard.set(&chosen);
                    return self.erase(self.caret);
                }
            }
            Key::Char('v') if ctrl => return self.paste(clipboard),
            Key::Insert if shift => return self.paste(clipboard),
            _ => return FieldKey::Ignored,
        }

        FieldKey::Moved
    }

    fn paste(&mut self, clipboard: &mut dyn Clipboard) -> FieldKey {
        self.insert(&clipboard.get().unwrap_or_default().replace("\r\n", "\n"));
        FieldKey::Changed
    }

    /// Acts on a key: typing, erasing, moving, selecting and the
    /// clipboard. Enter, Tab and Escape belong to whoever has the field,
    /// and so do Up and Down on its first and last line.
    pub fn key(&mut self, press: &KeyPress, clipboard: &mut dyn Clipboard) -> FieldKey {
        let by_word = moves_words(press);

        if press.modifiers.alt && !by_word && press.text.is_none() {
            return FieldKey::Ignored;
        }

        if let Some(target) = self.target(press) {
            self.place(target, press.modifiers.shift);
            return FieldKey::Moved;
        }

        match (press.key, &press.text) {
            (Key::Backspace, _) => self.erase(self.left(by_word)),
            (Key::Delete, _) => self.erase(self.right(by_word)),
            (Key::Enter | Key::Tab | Key::Escape, _) => FieldKey::Ignored,
            (_, Some(text)) => {
                self.insert(text);
                FieldKey::Changed
            }
            _ => self.clipboard_key(press, clipboard),
        }
    }

    /// [`TextField::key`] for a field of one line: line breaks in what is
    /// pasted become `gap`, and Up and Down are left alone.
    pub fn line_key(&mut self, press: &KeyPress, clipboard: &mut dyn Clipboard, gap: &str) -> FieldKey {
        if matches!(press.key, Key::Up | Key::Down) {
            return FieldKey::Ignored;
        }

        let done = self.key(press, clipboard);

        if done == FieldKey::Changed && self.text.contains('\n') {
            let after = self.text[self.caret..].replace('\n', gap);
            let before = self.text[..self.caret].trim_end_matches('\n').replace('\n', gap);
            *self = Self { caret: before.len(), anchor: before.len(), text: before + &after };
        }

        done
    }
}

/// The byte offset in `text` nearest to `x`, when `width` measures the
/// text before an offset.
pub fn offset_at(text: &str, x: f32, width: impl Fn(&str) -> f32) -> usize {
    let stops: Vec<usize> = text.char_indices().map(|(at, _)| at).chain([text.len()]).collect();
    let after = stops.partition_point(|at| width(&text[..*at]) <= x);
    let (before, after) = (stops[after.saturating_sub(1)], stops[after.min(stops.len() - 1)]);

    match x - width(&text[..before]) <= width(&text[..after]) - x {
        true => before,
        false => after,
    }
}

/// The rows `text` takes when each holds `columns` characters: broken
/// at line breaks, after spaces where possible, and inside a word that
/// is longer than a row.
pub fn wrapped_rows(text: &str, columns: usize) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let (mut start, mut space, mut count) = (0, None, 0);

    for (at, c) in text.char_indices() {
        if c == '\n' {
            rows.push(start..at);
            (start, space, count) = (at + 1, None, 0);
            continue;
        }

        if count >= columns.max(1) {
            let cut = space.take().unwrap_or(at);
            rows.push(start..cut);
            count = text[cut..at].chars().count();
            start = cut;
        }

        count += 1;

        if c == ' ' {
            space = Some(at + 1);
        }
    }

    rows.push(start..text.len());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::MemoryClipboard;
    use aide_ui::Modifiers;

    const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::CTRL };

    fn press(field: &mut TextField, clipboard: &mut MemoryClipboard, (key, modifiers): (Key, Modifiers)) -> FieldKey {
        field.line_key(&KeyPress { key, modifiers, text: None }, clipboard, " ")
    }

    fn typed(field: &mut TextField, text: &str) {
        let press = KeyPress { key: Key::Char('x'), modifiers: Modifiers::NONE, text: Some(text.into()) };
        assert_eq!(field.key(&press, &mut MemoryClipboard::default()), FieldKey::Changed);
    }

    #[test]
    fn the_caret_moves_and_text_goes_in_where_it_is() {
        let (mut field, mut clipboard) = (TextField::from("one_two añb"), MemoryClipboard::default());
        press(&mut field, &mut clipboard, (Key::Left, Modifiers::NONE));
        press(&mut field, &mut clipboard, (Key::Left, Modifiers::NONE));
        typed(&mut field, "X");
        assert_eq!(field, "one_two aXñb");
        press(&mut field, &mut clipboard, (Key::Delete, Modifiers::NONE));
        assert_eq!(field, "one_two aXb");
        press(&mut field, &mut clipboard, (Key::Backspace, Modifiers::CTRL));
        assert_eq!(field, "one_two b");
        press(&mut field, &mut clipboard, (Key::Left, Modifiers::CTRL));
        assert_eq!(field.caret(), 0);
        press(&mut field, &mut clipboard, (Key::Right, CTRL_SHIFT));
        assert_eq!(field.selection(), 0..8);
        press(&mut field, &mut clipboard, (Key::Right, Modifiers::NONE));
        assert_eq!((field.caret(), field.selection().is_empty()), (8, true));
    }

    #[test]
    fn copy_cut_paste_and_select_all() {
        let (mut field, mut clipboard) = (TextField::from("alpha beta"), MemoryClipboard::default());
        press(&mut field, &mut clipboard, (Key::Left, CTRL_SHIFT));
        assert_eq!(press(&mut field, &mut clipboard, (Key::Char('c'), Modifiers::CTRL)), FieldKey::Moved);
        assert_eq!(clipboard.get().as_deref(), Some("beta"));
        press(&mut field, &mut clipboard, (Key::Char('a'), Modifiers::CTRL));
        assert_eq!(press(&mut field, &mut clipboard, (Key::Char('x'), Modifiers::CTRL)), FieldKey::Changed);
        assert_eq!((field.as_str(), clipboard.get().as_deref()), ("", Some("alpha beta")));
        clipboard.set("two\r\nlines\r\n");
        press(&mut field, &mut clipboard, (Key::Char('v'), Modifiers::CTRL));
        assert_eq!(field, "two lines", "a field of one line stays one");
        press(&mut field, &mut clipboard, (Key::Char('c'), Modifiers::CTRL));
        assert_eq!(clipboard.get().as_deref(), Some("two\r\nlines\r\n"), "nothing selected, nothing copied");
        assert_eq!(press(&mut field, &mut clipboard, (Key::Char('p'), Modifiers::CTRL)), FieldKey::Ignored);
        assert_eq!(press(&mut field, &mut clipboard, (Key::Enter, Modifiers::NONE)), FieldKey::Ignored);
    }

    #[test]
    fn text_that_was_filled_in_is_replaced_by_typing() {
        let mut field = TextField::selected("old".into());
        typed(&mut field, "n");
        assert_eq!(field, "n");
        assert_eq!((field.take().as_str(), field.is_empty()), ("n", true));
    }

    #[test]
    fn up_and_down_move_between_the_lines_of_a_message() {
        let mut field = TextField::from("first\nab\nthird");
        let mut clipboard = MemoryClipboard::default();
        let mut go = |field: &mut TextField, key: Key| field.key(&KeyPress { key, modifiers: Modifiers::NONE, text: None }, &mut clipboard);
        go(&mut field, Key::Up);
        assert_eq!(field.caret(), 8, "the line is shorter");
        go(&mut field, Key::Up);
        assert_eq!((field.caret(), go(&mut field, Key::Up)), (2, FieldKey::Ignored));
        go(&mut field, Key::Down);
        go(&mut field, Key::Down);
        assert_eq!((field.caret(), go(&mut field, Key::Down)), (11, FieldKey::Ignored));
        go(&mut field, Key::Home);
        assert_eq!(field.caret(), 9);
    }

    #[test]
    fn a_double_click_takes_the_word() {
        let mut field = TextField::from("let größe = 1");
        field.select_word(6);
        assert_eq!(&field[field.selection()], "größe");
        field.select_word(12);
        assert_eq!(&field[field.selection()], "=");
    }

    #[test]
    fn a_click_lands_between_the_nearest_characters() {
        let width = |text: &str| text.chars().count() as f32 * 10.0;
        assert_eq!([-5.0, 4.0, 6.0, 16.0, 99.0].map(|x| offset_at("añb", x, width)), [0, 0, 1, 3, 4]);
        assert_eq!(offset_at("", 30.0, width), 0);
    }

    #[test]
    fn long_text_wraps_after_spaces() {
        let text = "one two three\nabcdefghij";
        let rows: Vec<&str> = wrapped_rows(text, 8).into_iter().map(|row| &text[row]).collect();
        assert_eq!(rows, ["one two ", "three", "abcdefgh", "ij"]);
        assert_eq!(wrapped_rows("", 8).len(), 1);
        assert_eq!(wrapped_rows("a\n", 8), [0..1, 2..2]);
    }
}
