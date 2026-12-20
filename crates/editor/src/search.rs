use aide_text::{char_class, CharClass, Rope};
use std::ops::Range;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
}

/// Every match of `needle`, as char ranges, in document order.
pub fn find_all(rope: &Rope, needle: &str, options: SearchOptions) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }

    let haystack: Vec<char> = rope.chars().map(|c| fold(c, options)).collect();
    let pattern: Vec<char> = needle.chars().map(|c| fold(c, options)).collect();
    let mut matches = Vec::new();
    let mut start = 0;

    while start + pattern.len() <= haystack.len() {
        if haystack[start..start + pattern.len()] == pattern[..] && word_ok(&haystack, start, pattern.len(), options) {
            matches.push(start..start + pattern.len());
            start += pattern.len();
            continue;
        }

        start += 1;
    }

    matches
}

/// First match at or after `from`, wrapping to the top of the document.
pub fn find_next(rope: &Rope, needle: &str, from: usize, options: SearchOptions) -> Option<Range<usize>> {
    let matches = find_all(rope, needle, options);
    matches.iter().find(|range| range.start >= from).or(matches.first()).cloned()
}

fn fold(c: char, options: SearchOptions) -> char {
    if options.case_sensitive {
        return c;
    }

    c.to_lowercase().next().unwrap_or(c)
}

fn word_ok(haystack: &[char], start: usize, len: usize, options: SearchOptions) -> bool {
    if !options.whole_word {
        return true;
    }

    let before = start > 0 && char_class(haystack[start - 1]) == CharClass::Word;
    let after = start + len < haystack.len() && char_class(haystack[start + len]) == CharClass::Word;
    !before && !after
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_case_insensitive_matches() {
        let rope = Rope::from_str("Foo foo FOO food");
        assert_eq!(find_all(&rope, "foo", SearchOptions::default()).len(), 4);
        let exact = SearchOptions { case_sensitive: true, whole_word: true };
        assert_eq!(find_all(&rope, "foo", exact), vec![4..7]);
    }

    #[test]
    fn find_next_wraps() {
        let rope = Rope::from_str("ab ab");
        assert_eq!(find_next(&rope, "ab", 1, SearchOptions::default()), Some(3..5));
        assert_eq!(find_next(&rope, "ab", 4, SearchOptions::default()), Some(0..2));
        assert_eq!(find_next(&rope, "zz", 0, SearchOptions::default()), None);
    }
}
