//! How the text of a file is stored as bytes. A file is written back the
//! way it was read, so that saving changes nothing but what was edited.

/// The ways of storing text that are told apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// UTF-8 that begins with a byte order mark.
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// The usual one byte a character of western Windows; every sequence
    /// of bytes is valid in it, so it also stands for unknown ones.
    Windows1252,
}

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF16_LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16_BE_BOM: &[u8] = &[0xFE, 0xFF];

/// How much of a file is looked at to tell whether it is text.
const BINARY_PROBE: usize = 8192;

/// The characters of the bytes 0x80 to 0x9F in Windows-1252; the others
/// are those of Unicode. The five bytes without one stand for themselves.
const HIGH: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}',
    '\u{8D}', '\u{17D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}',
    '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

impl Encoding {
    pub const ALL: [Encoding; 5] = [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Windows1252];

    /// The name shown in the status bar.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Windows1252 => "Windows-1252",
        }
    }

    /// The bytes of `text`; `None` when it has a character that cannot be
    /// stored this way.
    pub fn encode(self, text: &str) -> Option<Vec<u8>> {
        match self {
            Encoding::Utf8 => Some(text.as_bytes().to_vec()),
            Encoding::Utf8Bom => Some([UTF8_BOM, text.as_bytes()].concat()),
            Encoding::Utf16Le => Some(UTF16_LE_BOM.iter().copied().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()),
            Encoding::Utf16Be => Some(UTF16_BE_BOM.iter().copied().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect()),
            Encoding::Windows1252 => text.chars().map(byte_of).collect(),
        }
    }

    /// The bytes of `text`, as UTF-8 when it has a character that cannot
    /// be stored this way, and the way that was used.
    pub fn encode_or_utf8(self, text: &str) -> (Vec<u8>, Encoding) {
        match self.encode(text) {
            Some(bytes) => (bytes, self),
            None => (text.as_bytes().to_vec(), Encoding::Utf8),
        }
    }
}

/// The text in `bytes` and how it is stored. Valid UTF-8, the usual case,
/// is taken over without a copy. No bytes are lost: encoding the text the
/// same way gives them back.
pub fn decode(bytes: Vec<u8>) -> (String, Encoding) {
    let utf16 = match bytes.get(..2) {
        Some(UTF16_LE_BOM) => Some((Encoding::Utf16Le, u16::from_le_bytes as fn([u8; 2]) -> u16)),
        Some(UTF16_BE_BOM) => Some((Encoding::Utf16Be, u16::from_be_bytes as fn([u8; 2]) -> u16)),
        _ => None,
    };

    if let Some(decoded) = utf16.and_then(|(encoding, unit)| Some((from_utf16(&bytes[2..], unit)?, encoding))) {
        return decoded;
    }

    match String::from_utf8(bytes) {
        Ok(text) => match text.strip_prefix('\u{FEFF}') {
            Some(rest) => (rest.to_string(), Encoding::Utf8Bom),
            None => (text, Encoding::Utf8),
        },
        Err(error) => (error.as_bytes().iter().map(|byte| char_of(*byte)).collect(), Encoding::Windows1252),
    }
}

/// Whether the bytes are not text: they have a zero byte near the start
/// and do not begin as UTF-16 does.
pub fn is_binary(bytes: &[u8]) -> bool {
    let utf16 = bytes.starts_with(UTF16_LE_BOM) || bytes.starts_with(UTF16_BE_BOM);
    !utf16 && bytes[..bytes.len().min(BINARY_PROBE)].contains(&0)
}

fn from_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
    String::from_utf16(&units).ok().filter(|_| rest.is_empty())
}

fn char_of(byte: u8) -> char {
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte) - 0x80],
        _ => char::from(byte),
    }
}

fn byte_of(c: char) -> Option<u8> {
    match HIGH.iter().position(|high| *high == c) {
        Some(index) => Some(0x80 + index as u8),
        None => u8::try_from(u32::from(c)).ok().filter(|byte| !(0x80..=0x9F).contains(byte)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatever_is_read_is_written_back_the_same() {
        let every_byte: Vec<u8> = (0..=255).collect();
        let samples: [(&[u8], &str, Encoding); 7] = [
            ("año".as_bytes(), "año", Encoding::Utf8),
            (b"\xEF\xBB\xBFhi", "hi", Encoding::Utf8Bom),
            (b"\xFF\xFEh\0i\0", "hi", Encoding::Utf16Le),
            (b"\xFE\xFF\0h\0i", "hi", Encoding::Utf16Be),
            (b"a\xF1o \x80", "año €", Encoding::Windows1252),
            (b"", "", Encoding::Utf8),
            (b"\xFF\xFEodd", "\u{FF}\u{FE}odd", Encoding::Windows1252),
        ];

        for (bytes, text, encoding) in samples {
            assert_eq!(decode(bytes.to_vec()), (text.to_string(), encoding));
            assert_eq!(encoding.encode(text).as_deref(), Some(bytes));
        }

        let (text, encoding) = decode(every_byte.clone());
        assert_eq!(encoding.encode(&text), Some(every_byte));
    }

    #[test]
    fn a_character_without_a_byte_cannot_be_stored() {
        assert_eq!(Encoding::Windows1252.encode("año → año"), None);
        assert_eq!(Encoding::Windows1252.encode("\u{80}"), None);
        assert_eq!(Encoding::Windows1252.encode_or_utf8("→"), ("→".into(), Encoding::Utf8));
        assert!(is_binary(b"a\0b") && !is_binary(b"\xFF\xFEa\0") && !is_binary(b"text"));
        assert_eq!(Encoding::Utf16Le.encode("→").as_deref(), Some(b"\xFF\xFE\x92\x21".as_slice()));
    }
}
