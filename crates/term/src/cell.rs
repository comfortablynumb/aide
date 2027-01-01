//! What a position of the terminal screen holds: a character and how
//! it is drawn.

/// A colour as programs name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// The terminal's own text or background colour.
    #[default]
    Default,
    /// One of the 256 colours of the palette.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    /// Text and background colours are swapped.
    pub inverse: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    /// `'\0'` in the second cell of a character two cells wide.
    pub ch: char,
    pub style: Style,
    /// The line was too long for the row: it goes on in the next one. Set
    /// on the last cell of a row.
    pub wraps: bool,
}

impl Cell {
    pub const BLANK: Cell = Cell {
        ch: ' ',
        style: Style { fg: Color::Default, bg: Color::Default, bold: false, dim: false, italic: false, underline: false, inverse: false },
        wraps: false,
    };

    pub fn new(ch: char, style: Style) -> Cell {
        Cell { ch, style, wraps: false }
    }

    /// An empty cell with the background of `style`, as erasing leaves.
    pub fn erased(style: Style) -> Cell {
        Cell::new(' ', Style { bg: style.bg, ..Style::default() })
    }

    /// The second half of a wide character.
    pub fn is_spacer(&self) -> bool {
        self.ch == '\0'
    }
}

/// The 16 named colours, as most terminals show them on a dark screen.
const NAMED: [(u8, u8, u8); 16] = [
    (0x1e, 0x1f, 0x22),
    (0xf0, 0x52, 0x4f),
    (0x5c, 0x96, 0x2c),
    (0xc8, 0xa0, 0x3c),
    (0x39, 0x93, 0xd4),
    (0xa7, 0x71, 0xbf),
    (0x00, 0xa3, 0xa3),
    (0xbc, 0xbe, 0xc4),
    (0x5a, 0x5d, 0x63),
    (0xff, 0x6b, 0x68),
    (0x7e, 0xc4, 0x4b),
    (0xe5, 0xc0, 0x5a),
    (0x6c, 0xb6, 0xf5),
    (0xc7, 0x92, 0xea),
    (0x3c, 0xd0, 0xd0),
    (0xff, 0xff, 0xff),
];

/// The same colours for a light screen: the bright ones are darker, and
/// white is a grey that can be read.
const NAMED_ON_LIGHT: [(u8, u8, u8); 16] = [
    (0x1f, 0x23, 0x28),
    (0xc6, 0x2f, 0x3e),
    (0x2a, 0x7d, 0x3c),
    (0x94, 0x62, 0x00),
    (0x1a, 0x66, 0xc9),
    (0x86, 0x30, 0x8a),
    (0x0e, 0x74, 0x90),
    (0x56, 0x5c, 0x66),
    (0x6e, 0x75, 0x80),
    (0xd9, 0x3f, 0x4d),
    (0x3a, 0x92, 0x4d),
    (0xa8, 0x72, 0x0a),
    (0x2b, 0x7b, 0xe0),
    (0x9d, 0x45, 0xa1),
    (0x14, 0x8a, 0xa8),
    (0x3a, 0x40, 0x49),
];

/// Like [`palette`], for a screen with a light background.
pub fn palette_on_light(index: u8) -> (u8, u8, u8) {
    NAMED_ON_LIGHT.get(index as usize).copied().unwrap_or_else(|| palette(index))
}

/// The red, green and blue of a palette colour: the 16 named ones, a
/// cube of 216 colours, then 24 greys.
pub fn palette(index: u8) -> (u8, u8, u8) {
    let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };

    match index {
        0..=15 => NAMED[index as usize],
        16..=231 => {
            let cube = index - 16;
            (level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
        _ => {
            let grey = 8 + (index - 232) * 10;
            (grey, grey, grey)
        }
    }
}

/// How many cells a character takes: none for marks that combine with
/// the character before them, two for East Asian wide characters and
/// emoji, one otherwise.
pub fn char_width(c: char) -> usize {
    let code = c as u32;
    let combining = matches!(code, 0x0300..=0x036F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF);
    let wide = matches!(
        code,
        0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F900..=0x1FAFF
            | 0x20000..=0x3FFFD
    );

    match (combining, wide) {
        (true, _) => 0,
        (false, true) => 2,
        (false, false) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_has_named_colours_a_cube_and_greys() {
        assert_eq!(palette(15), (255, 255, 255));
        assert_eq!((palette(16), palette(196), palette(231)), ((0, 0, 0), (255, 0, 0), (255, 255, 255)));
        assert_eq!((palette(232), palette(255)), ((8, 8, 8), (238, 238, 238)));
    }

    #[test]
    fn characters_take_no_one_or_two_cells() {
        assert_eq!((char_width('a'), char_width('\u{2500}'), char_width('\u{4e2d}'), char_width('\u{1F600}'), char_width('\u{0301}')), (1, 1, 2, 2, 0));
    }
}
