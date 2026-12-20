/// Result of matching a query against a candidate string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    /// Char indices of the candidate that matched, for highlighting.
    pub positions: Vec<usize>,
}

const MATCH: i32 = 16;
const CONSECUTIVE: i32 = 12;
const BOUNDARY: i32 = 10;
const GAP: i32 = 1;

/// Subsequence match with bonuses for consecutive chars and word starts.
/// Case-insensitive; returns `None` when `query` is not a subsequence.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    let chars: Vec<char> = candidate.chars().collect();
    let mut positions = Vec::new();
    let mut score = 0;
    let mut next = 0;

    for wanted in query.chars().filter(|c| !c.is_whitespace()) {
        let found = find_from(&chars, next, wanted)?;
        score += MATCH - GAP * (found - next).min(8) as i32;

        if found > 0 && positions.last() == Some(&(found - 1)) {
            score += CONSECUTIVE;
        }

        if is_boundary(&chars, found) {
            score += BOUNDARY;
        }

        positions.push(found);
        next = found + 1;
    }

    score -= (chars.len() / 8) as i32;
    Some(FuzzyMatch { score, positions })
}

/// Lower case of one character, without allocating for plain ASCII.
fn lower(c: char) -> char {
    match c.is_ascii() {
        true => c.to_ascii_lowercase(),
        false => c.to_lowercase().next().unwrap_or(c),
    }
}

/// True when [`fuzzy_score`] would match: the characters of `query`
/// appear in `candidate` in that order, whatever their case. Allocates
/// nothing, so it rules out most of a long list cheaply.
pub fn is_subsequence(query: &str, candidate: &str) -> bool {
    let mut candidates = candidate.chars().map(lower);
    query.chars().filter(|c| !c.is_whitespace()).map(lower).all(|wanted| candidates.any(|c| c == wanted))
}

fn find_from(chars: &[char], start: usize, wanted: char) -> Option<usize> {
    let wanted = lower(wanted);
    (start..chars.len()).find(|&index| lower(chars[index]) == wanted)
}

fn is_boundary(chars: &[char], index: usize) -> bool {
    if index == 0 {
        return true;
    }

    let previous = chars[index - 1];
    let current = chars[index];
    matches!(previous, '/' | '\\' | '_' | '-' | '.' | ' ') || (previous.is_lowercase() && current.is_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_subsequences() {
        assert!(fuzzy_score("xyz", "main.rs").is_none());
        assert!(fuzzy_score("", "main.rs").is_some());
    }

    #[test]
    fn prefers_word_starts_and_consecutive_runs() {
        let boundary = fuzzy_score("fi", "file_index.rs").unwrap();
        let scattered = fuzzy_score("fi", "buffer_view.rs").unwrap();
        assert!(boundary.score > scattered.score);
        let camel = fuzzy_score("FI", "FileIndex").unwrap();
        assert_eq!(camel.positions, vec![0, 1]);
    }

    #[test]
    fn the_cheap_check_agrees_with_the_score() {
        for (query, candidate) in [("xyz", "main.rs"), ("", "main.rs"), ("MAIN", "src/main.rs"), ("m r", "main.rs"), ("ñu", "Ñandú"), ("rs", "sr")] {
            assert_eq!(is_subsequence(query, candidate), fuzzy_score(query, candidate).is_some(), "{query} in {candidate}");
        }
    }

    #[test]
    fn is_case_insensitive() {
        assert!(fuzzy_score("MAIN", "src/main.rs").is_some());
    }
}
