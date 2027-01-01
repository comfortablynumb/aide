//! Small shared helpers.

use aide_ui::Rect;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);

    for chunk in bytes.chunks(3) {
        let block = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let value = u32::from(block[0]) << 16 | u32::from(block[1]) << 8 | u32::from(block[2]);

        for index in 0..4 {
            if index <= chunk.len() {
                output.push(ALPHABET[(value >> (18 - 6 * index) & 63) as usize] as char);
            } else {
                output.push('=');
            }
        }
    }

    output
}

/// A number that differs for different bytes; the same one always and
/// everywhere, so that it can name files.
pub fn hash_of(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// `1 file`, `2 files`: a count with its noun, `plural` being the ending.
pub fn count_of(count: usize, what: &str, plural: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { plural })
}

/// Shortens `text` to at most `max` chars, ending with `…` when cut.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }

    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// The name of a program without its folder and without the extension
/// Windows gives programs: `C:/bin/npx.cmd` is `npx`.
pub fn program_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower = name.to_lowercase();
    let extension = [".exe", ".cmd", ".bat"].into_iter().find(|extension| lower.ends_with(extension));
    name[..name.len() - extension.map_or(0, str::len)].to_string()
}

/// Whether `word` stands in `text` as a whole identifier.
pub fn contains_word(text: &str, word: &str) -> bool {
    let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
    let free = |neighbour: Option<char>| !neighbour.is_some_and(is_part);
    let found = |(at, _): (usize, &str)| free(text[..at].chars().next_back()) && free(text[at + word.len()..].chars().next());
    !word.is_empty() && text.match_indices(word).any(found)
}

/// Rows of height `row` that fit in `area`.
pub fn rows_in(area: Rect, row: f32) -> usize {
    ((area.h / row).floor() as usize).max(1)
}

/// Scroll position that keeps `index` among `visible` rows.
pub fn reveal(scroll: usize, index: usize, visible: usize) -> usize {
    scroll.min(index).max((index + 1).saturating_sub(visible))
}

/// The one edit that turns `from` into `to`.
pub fn smallest_edit(from: &str, to: &str) -> aide_text::Edit {
    let (from, to): (Vec<char>, Vec<char>) = (from.chars().collect(), to.chars().collect());
    let start = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let end = from[start..].iter().rev().zip(to[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    aide_text::Edit::new(start, from.len() - end, to[start..to.len() - end].iter().collect::<String>())
}

/// `text` with its first letter in upper case.
pub(crate) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// How long something took, for people: `<1 ms`, `12 ms`, `3.4 s`, `2 min 5 s`.
pub fn duration(millis: f32) -> String {
    let seconds = (millis / 1000.0).round() as u64;

    match millis {
        _ if millis < 1.0 => "<1 ms".to_string(),
        _ if millis < 999.5 => format!("{millis:.0} ms"),
        _ if seconds < 60 => format!("{:.1} s", millis / 1000.0),
        _ => format!("{} min {} s", seconds / 60, seconds % 60),
    }
}

/// The size of a file for people: `12 bytes`, `3.4 KB`, `12 MB`.
pub fn file_size(bytes: u64) -> String {
    const STEP: f64 = 1024.0;
    let kilobytes = bytes as f64 / STEP;
    let (value, unit) = if kilobytes < STEP { (kilobytes, "KB") } else { (kilobytes / STEP, "MB") };

    match (bytes < STEP as u64, value < 10.0) {
        (true, _) => count_of(bytes as usize, "byte", "s"),
        (false, true) => format!("{value:.1} {unit}"),
        (false, false) => format!("{value:.0} {unit}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sizes_are_short() {
        let sizes: Vec<String> = [1, 900, 1536, 20_480, 3_145_728, 104_857_600].into_iter().map(file_size).collect();
        assert_eq!(sizes, ["1 byte", "900 bytes", "1.5 KB", "20 KB", "3.0 MB", "100 MB"]);
    }

    #[test]
    fn durations_are_short() {
        let texts = [0.2, 1.0, 12.4, 999.4, 999.6, 3_440.0, 59_960.0, 125_000.0].map(duration);
        assert_eq!(texts, ["<1 ms", "1 ms", "12 ms", "999 ms", "1.0 s", "3.4 s", "1 min 0 s", "2 min 5 s"]);
    }

    #[test]
    fn only_the_part_that_differs_is_edited() {
        assert_eq!(smallest_edit("abcd", "abXd"), aide_text::Edit::new(2, 3, "X"));
        assert_eq!(smallest_edit("aa", "aaa"), aide_text::Edit::new(2, 2, "a"));
        assert_eq!(smallest_edit("same", "same"), aide_text::Edit::new(4, 4, ""));
    }

    #[test]
    fn words_are_found_whole_only() {
        assert!(contains_word("total += n * n;", "n") && contains_word("f(total)", "total"));
        assert!(!contains_word("subtotal = 1", "total") && !contains_word("total_x", "total") && !contains_word("x", ""));
    }

    #[test]
    fn encodes_base64_with_padding() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn truncates_long_text() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
    }

    #[test]
    fn program_names_lose_folder_and_extension() {
        assert_eq!(program_name("C:/bin/npx.cmd"), "npx");
        assert_eq!(program_name("C:\\tools\\Agent.EXE"), "Agent");
        assert_eq!((program_name("/usr/bin/opencode"), program_name("python"), program_name("")), ("opencode".into(), "python".into(), String::new()));
    }
}
