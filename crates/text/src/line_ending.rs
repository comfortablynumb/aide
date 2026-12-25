use serde::{Deserialize, Serialize};

/// Line terminator used when a buffer is written back to disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    pub const ALL: [LineEnding; 2] = [LineEnding::Lf, LineEnding::CrLf];

    pub fn name(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }

    /// Picks the ending used by the first line break in `text`.
    pub fn detect(text: &str) -> Self {
        match text.find('\n') {
            Some(index) if index > 0 && text.as_bytes()[index - 1] == b'\r' => LineEnding::CrLf,
            _ => LineEnding::Lf,
        }
    }

    /// Converts every `\r\n` and lone `\r` to `\n`, the in-memory form.
    /// Text that is already in that form is borrowed, not copied.
    pub fn normalize(text: &str) -> std::borrow::Cow<'_, str> {
        if !text.contains('\r') {
            return std::borrow::Cow::Borrowed(text);
        }

        std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_crlf_and_lf() {
        assert_eq!(LineEnding::detect("a\r\nb"), LineEnding::CrLf);
        assert_eq!(LineEnding::detect("a\nb\r\n"), LineEnding::Lf);
        assert_eq!(LineEnding::detect("no break"), LineEnding::Lf);
    }

    #[test]
    fn normalizes_mixed_endings() {
        assert_eq!(LineEnding::normalize("a\r\nb\rc\n"), "a\nb\nc\n");
        assert!(matches!(LineEnding::normalize("a\nb"), std::borrow::Cow::Borrowed("a\nb")));
    }
}
