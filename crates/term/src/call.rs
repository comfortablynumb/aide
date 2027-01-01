//! How programs call their user: with the bell, or with a message for the
//! notifications that some terminals show.

/// Longer messages are cut: a notification shows a few lines.
const LONGEST: usize = 300;

/// The message of `OSC 9 ; text` and `OSC 777 ; notify ; title ; text`.
pub(crate) fn message_of(params: &[&[u8]]) -> Option<String> {
    let text = match params {
        // With a number first it is another request, such as the progress
        // that is shown on the taskbar.
        [b"9", first, ..] if first.iter().all(u8::is_ascii_digit) => return None,
        [b"9", text @ ..] | [b"777", b"notify", _, text @ ..] if !text.is_empty() => text.join(&b';'),
        [b"777", b"notify", title] => title.to_vec(),
        _ => return None,
    };
    let shown = |c: char| if c.is_control() { ' ' } else { c };
    let text: String = String::from_utf8_lossy(&text).chars().take(LONGEST).map(shown).collect();
    Some(text.trim().to_string()).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use crate::Screen;

    #[test]
    fn the_bell_and_messages_call_the_user() {
        let call = |written: &str| {
            let mut screen = Screen::new(4, 20);
            screen.feed(written.as_bytes());
            (screen.take_call(), screen.take_call())
        };
        let says = |text: &str| (Some(text.to_string()), None);
        assert_eq!(call("building"), (None, None));
        assert_eq!(call("done\x07"), says(""));
        assert_eq!(call("\x1b]9;Claude needs your permission; once\x07"), says("Claude needs your permission; once"));
        assert_eq!(call("\x1b]777;notify;Claude Code;Waiting for your input\x1b\\"), says("Waiting for your input"));
        assert_eq!(call("\x1b]777;notify;Tests passed\x07"), says("Tests passed"));
        assert_eq!(call("\x1b]9;Two\u{85}lines\x07\x07"), says("Two lines"), "the bell after a message adds nothing");
        assert_eq!(call("\x07\x1b]9;More\x07"), says("More"));
    }

    #[test]
    fn other_requests_of_the_same_kind_do_not() {
        for written in ["\x1b]9;4;1;50\x07", "\x1b]9;9;C:/work\x1b\\", "\x1b]9;\x07", "\x1b]0;title\x07", "\x1b]777;precmd\x07", "\x1b]9;  \x07"] {
            let mut screen = Screen::new(4, 20);
            screen.feed(written.as_bytes());
            assert_eq!(screen.take_call(), None, "{written:?}");
        }
    }

    #[test]
    fn a_long_message_is_cut() {
        let mut screen = Screen::new(4, 20);
        screen.feed(format!("\x1b]9;{}\x07", "\u{e9}".repeat(900)).as_bytes());
        assert_eq!(screen.take_call().unwrap().chars().count(), super::LONGEST);
    }
}
