//! Keys as the bytes a terminal sends to the program running in it.

use crate::screen::Modes;
use aide_ui::{Key, KeyPress, Modifiers};

/// `1 + shift + 2 alt + 4 ctrl`, as sequences name the modifiers held.
fn modifier_code(modifiers: Modifiers) -> u8 {
    1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl)
}

/// A key named by a letter (`ESC [ A`): with modifiers `ESC [ 1 ; m A`,
/// and in application mode without them `ESC O A`.
fn lettered(letter: char, modifiers: Modifiers, application: bool) -> String {
    match (modifier_code(modifiers), application) {
        (1, true) => format!("\x1bO{letter}"),
        (1, false) => format!("\x1b[{letter}"),
        (code, _) => format!("\x1b[1;{code}{letter}"),
    }
}

/// A key named by a number (`ESC [ 3 ~`): with modifiers `ESC [ 3 ; m ~`.
fn numbered(number: u8, modifiers: Modifiers) -> String {
    match modifier_code(modifiers) {
        1 => format!("\x1b[{number}~"),
        code => format!("\x1b[{number};{code}~"),
    }
}

fn function_key(number: u8, modifiers: Modifiers) -> Option<String> {
    let code = match number {
        1..=4 => return Some(lettered(['P', 'Q', 'R', 'S'][number as usize - 1], modifiers, true)),
        5 => 15,
        6..=10 => number + 11,
        11 | 12 => number + 12,
        _ => return None,
    };
    Some(numbered(code, modifiers))
}

/// A character key: with Ctrl the control character of the letter,
/// with Alt the character after an escape. Keys that type a character
/// while Alt is held send that: with AltGr, and with Option on a Mac,
/// many layouts type `@`, `[` and `\\`.
fn character(c: char, press: &KeyPress) -> Option<String> {
    let modifiers = press.modifiers;
    let text = press.text.clone().filter(|text| !text.is_empty());

    if modifiers.alt && text.is_some() {
        return text;
    }

    let typed = text.unwrap_or_else(|| c.to_string());
    let control = match c.to_ascii_lowercase() {
        letter @ 'a'..='z' => Some((letter as u8 - b'a' + 1) as char),
        ' ' | '@' | '2' => Some('\0'),
        '[' | '3' => Some('\x1b'),
        '\\' | '4' => Some('\x1c'),
        ']' | '5' => Some('\x1d'),
        '6' | '^' => Some('\x1e'),
        '/' | '_' | '7' | '-' => Some('\x1f'),
        _ => None,
    };

    match (modifiers.ctrl, modifiers.alt) {
        (true, alt) => control.map(|control| format!("{}{control}", if alt { "\x1b" } else { "" })),
        (false, true) => Some(format!("\x1b{c}")),
        (false, false) => Some(typed),
    }
}

/// The bytes a key sends, if it sends any. Shift+Enter and Alt+Enter
/// send an escape before the line end, which programs that take
/// several lines of text read as "new line, do not send yet".
pub fn encode_key(press: &KeyPress, modes: Modes) -> Option<Vec<u8>> {
    let modifiers = press.modifiers;
    let escaped = |text: &str| if modifiers.alt { format!("\x1b{text}") } else { text.to_string() };
    let text = match press.key {
        Key::Char(c) => character(c, press)?,
        Key::Space => character(' ', press)?,
        Key::Enter if modifiers.shift || modifiers.alt => "\x1b\r".to_string(),
        Key::Enter => "\r".to_string(),
        Key::Tab if modifiers.shift => "\x1b[Z".to_string(),
        Key::Tab => "\t".to_string(),
        Key::Backspace if modifiers.ctrl => escaped("\x08"),
        Key::Backspace => escaped("\x7f"),
        Key::Escape => "\x1b".to_string(),
        Key::Up => lettered('A', modifiers, modes.app_cursor),
        Key::Down => lettered('B', modifiers, modes.app_cursor),
        Key::Right => lettered('C', modifiers, modes.app_cursor),
        Key::Left => lettered('D', modifiers, modes.app_cursor),
        Key::Home => lettered('H', modifiers, modes.app_cursor),
        Key::End => lettered('F', modifiers, modes.app_cursor),
        Key::Insert => numbered(2, modifiers),
        Key::Delete => numbered(3, modifiers),
        Key::PageUp => numbered(5, modifiers),
        Key::PageDown => numbered(6, modifiers),
        Key::F(number) => function_key(number, modifiers)?,
    };
    Some(text.into_bytes())
}

/// Pasted text as the program gets it: between marks when it asked for
/// them, so that it can tell a paste from typing; line ends as the
/// Enter key sends them. A mark inside the text is taken out, so that
/// the text cannot end the paste itself.
pub fn encode_paste(text: &str, modes: Modes) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");

    match modes.bracketed_paste {
        true => format!("\x1b[200~{}\x1b[201~", text.replace("\x1b[201~", "").replace("\x1b[200~", "")).into_bytes(),
        false => text.into_bytes(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(key: Key, modifiers: Modifiers, text: Option<&str>) -> String {
        let press = KeyPress { key, modifiers, text: text.map(str::to_string) };
        String::from_utf8(encode_key(&press, Modes::default()).unwrap_or_default()).unwrap()
    }

    const CTRL_SHIFT: Modifiers = Modifiers { ctrl: true, shift: true, alt: false, meta: false };

    #[test]
    fn typing_control_and_alt_keys_send_what_programs_expect() {
        assert_eq!(sent(Key::Char('a'), Modifiers::NONE, Some("a")), "a");
        assert_eq!(sent(Key::Char('a'), Modifiers::SHIFT, Some("A")), "A");
        assert_eq!(sent(Key::Char('\u{e9}'), Modifiers::NONE, Some("\u{e9}")), "\u{e9}");
        assert_eq!(sent(Key::Char('c'), Modifiers::CTRL, None), "\x03");
        assert_eq!(sent(Key::Char('R'), Modifiers::CTRL, None), "\x12");
        assert_eq!(sent(Key::Char('b'), Modifiers::ALT, None), "\x1bb");
        assert_eq!(sent(Key::Char('@'), Modifiers { alt: true, ..Modifiers::CTRL }, Some("@")), "@", "AltGr");
        assert_eq!(sent(Key::Char('2'), Modifiers::ALT, Some("@")), "@", "Option on a Mac");
        assert_eq!(sent(Key::Char('q'), Modifiers { alt: true, ..Modifiers::CTRL }, None), "\x1b\x11");
        assert_eq!(sent(Key::Space, Modifiers::NONE, Some(" ")), " ");
        assert_eq!(sent(Key::Space, Modifiers::CTRL, None), "\0");
        assert_eq!(sent(Key::Char('.'), Modifiers::CTRL, None), "", "no control character for it");
    }

    #[test]
    fn editing_and_navigation_keys_send_their_sequences() {
        assert_eq!((sent(Key::Enter, Modifiers::NONE, None), sent(Key::Enter, Modifiers::SHIFT, None)), ("\r".into(), "\x1b\r".into()));
        assert_eq!((sent(Key::Tab, Modifiers::NONE, None), sent(Key::Tab, Modifiers::SHIFT, None)), ("\t".into(), "\x1b[Z".into()));
        assert_eq!((sent(Key::Backspace, Modifiers::NONE, None), sent(Key::Backspace, Modifiers::ALT, None)), ("\x7f".into(), "\x1b\x7f".into()));
        assert_eq!((sent(Key::Escape, Modifiers::NONE, None), sent(Key::Delete, Modifiers::NONE, None)), ("\x1b".into(), "\x1b[3~".into()));
        assert_eq!((sent(Key::Up, Modifiers::NONE, None), sent(Key::Left, Modifiers::CTRL, None)), ("\x1b[A".into(), "\x1b[1;5D".into()));
        assert_eq!((sent(Key::Home, CTRL_SHIFT, None), sent(Key::PageDown, Modifiers::SHIFT, None)), ("\x1b[1;6H".into(), "\x1b[6;2~".into()));
        assert_eq!((sent(Key::F(1), Modifiers::NONE, None), sent(Key::F(5), Modifiers::NONE, None)), ("\x1bOP".into(), "\x1b[15~".into()));
        assert_eq!((sent(Key::F(12), Modifiers::NONE, None), sent(Key::F(13), Modifiers::NONE, None)), ("\x1b[24~".into(), String::new()));
        let application = Modes { app_cursor: true, bracketed_paste: false };
        let press = KeyPress { key: Key::Up, modifiers: Modifiers::NONE, text: None };
        assert_eq!(encode_key(&press, application).unwrap(), b"\x1bOA");
    }

    #[test]
    fn a_paste_is_marked_when_the_program_asked_for_it() {
        let marked = Modes { app_cursor: false, bracketed_paste: true };
        assert_eq!(encode_paste("a\r\nb\nc", Modes::default()), b"a\rb\rc");
        assert_eq!(encode_paste("x\x1b[201~y", marked), b"\x1b[200~xy\x1b[201~");
    }
}
