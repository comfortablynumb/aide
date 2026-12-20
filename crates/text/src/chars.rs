/// Coarse character category used for word-wise movement and selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharClass {
    Whitespace,
    Word,
    Punctuation,
}

/// Classifies a char for word boundaries. `_` counts as a word char.
pub fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        return CharClass::Whitespace;
    }

    if c.is_alphanumeric() || c == '_' {
        return CharClass::Word;
    }

    CharClass::Punctuation
}

/// True for letters, digits and `_`: the characters of an identifier.
pub fn is_word_char(c: char) -> bool {
    char_class(c) == CharClass::Word
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_chars() {
        assert_eq!(char_class(' '), CharClass::Whitespace);
        assert_eq!(char_class('_'), CharClass::Word);
        assert_eq!(char_class('é'), CharClass::Word);
        assert_eq!(char_class('+'), CharClass::Punctuation);
    }
}
