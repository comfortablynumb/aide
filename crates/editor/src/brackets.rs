//! Finding the bracket that belongs to the one at the caret.

use aide_text::{Rope, RopeExt};

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
/// How far the other bracket is looked for, so that a caret in a huge
/// file costs no more than in a small one.
const REACH: usize = 20_000;

/// The bracket next to the caret (the one after it first) and its
/// partner, as character offsets.
pub fn matching_bracket(rope: &Rope, caret: usize) -> Option<(usize, usize)> {
    let before = caret.checked_sub(1);
    [Some(caret), before].into_iter().flatten().find_map(|at| partner(rope, at).map(|other| (at, other)))
}

fn partner(rope: &Rope, at: usize) -> Option<usize> {
    let bracket = rope.char_at(at)?;
    let (open, close) = PAIRS.into_iter().find(|(open, close)| bracket == *open || bracket == *close)?;
    let mut depth = 0usize;
    let mut balance = |c: char, same: char, other: char| {
        depth += usize::from(c == same);
        depth -= usize::from(c == other && depth > 0);
        depth == 0
    };

    if bracket == open {
        let end = (at + REACH).min(rope.len_chars());
        return rope.slice(at..end).chars().position(|c| balance(c, open, close)).map(|steps| at + steps);
    }

    let slice = rope.slice(at.saturating_sub(REACH)..at + 1);
    let mut chars = slice.chars_at(slice.len_chars());
    std::iter::from_fn(|| chars.prev()).position(|c| balance(c, close, open)).map(|steps| at - steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_partner_on_either_side_of_the_caret() {
        let rope = Rope::from_str("f(a[1], (b))\n");
        assert_eq!(matching_bracket(&rope, 1), Some((1, 11)));
        assert_eq!(matching_bracket(&rope, 12), Some((11, 1)), "the caret after a bracket");
        assert_eq!(matching_bracket(&rope, 8), Some((8, 10)));
        assert_eq!(matching_bracket(&rope, 0), None);
        assert_eq!(matching_bracket(&Rope::from_str("(("), 0), None, "never closed");
        assert_eq!(matching_bracket(&Rope::from_str(""), 0), None);
    }
}
