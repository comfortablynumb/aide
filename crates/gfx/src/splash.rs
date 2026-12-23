//! The picture of the splash window: the name of the application on a
//! lit night sky with lines of code, and what is being loaded.

use crate::canvas::{Bar, Canvas, Rgb};
use crate::icon::Pixels;
use aide_ui::Font;

/// Size of the splash window in logical pixels.
pub(crate) const WIDTH: f32 = 520.0;
pub(crate) const HEIGHT: f32 = 300.0;

const MARGIN: f32 = 36.0;
const ICON: f32 = 72.0;
const ICON_TOP: f32 = 92.0;
const TOP_LEFT: Rgb = [11.0, 14.0, 34.0];
const BOTTOM_RIGHT: Rgb = [30.0, 24.0, 78.0];
const VIOLET: Rgb = [139.0, 92.0, 246.0];
const TEAL: Rgb = [45.0, 212.0, 191.0];
const BLUE: Rgb = [59.0, 130.0, 246.0];
const ORANGE: Rgb = [251.0, 146.0, 60.0];
const WHITE: Rgb = [255.0; 3];
const SOFT: Rgb = [176.0, 184.0, 220.0];

/// The lines of code in the background: indent, then the length and the
/// colour of each word.
type CodeLine = (f32, &'static [(f32, Rgb)]);
const CODE: &[CodeLine] = &[
    (0.0, &[(22.0, ORANGE), (58.0, BLUE), (34.0, SOFT)]),
    (18.0, &[(26.0, ORANGE), (40.0, SOFT), (64.0, TEAL)]),
    (18.0, &[(70.0, BLUE), (28.0, SOFT)]),
    (36.0, &[(30.0, VIOLET), (52.0, SOFT), (38.0, TEAL)]),
    (36.0, &[(84.0, SOFT)]),
    (54.0, &[(24.0, ORANGE), (62.0, TEAL)]),
    (36.0, &[(46.0, BLUE), (44.0, SOFT), (18.0, VIOLET)]),
    (18.0, &[(20.0, VIOLET), (76.0, SOFT)]),
    (18.0, &[(54.0, TEAL), (32.0, BLUE)]),
    (0.0, &[(12.0, SOFT)]),
];
const CODE_LEFT: f32 = 318.0;
const CODE_TOP: f32 = 34.0;
const CODE_STEP: f32 = 21.0;

/// What the splash window says besides the note.
#[derive(Debug, Clone, Copy)]
pub struct SplashText {
    pub name: &'static str,
    /// One line under the name.
    pub about: &'static str,
    /// Shown small in the lower right corner.
    pub version: &'static str,
}

/// A line of text on the picture, in logical pixels.
pub(crate) struct Line<'a> {
    pub text: &'a str,
    pub font: Font,
    pub size: f32,
    pub color: Rgb,
    /// Where the text starts, or ends when `to_the_left`; its top.
    pub x: f32,
    pub y: f32,
    pub to_the_left: bool,
}

/// Draws letters on a canvas; `scale` is physical pixels per logical one.
pub(crate) trait Lettering {
    fn draw(&mut self, canvas: &mut Canvas, line: &Line<'_>, scale: f32);
}

/// The picture without the note, kept to put new notes on.
pub(crate) struct SplashPicture {
    base: Canvas,
    scale: f32,
}

impl SplashPicture {
    pub(crate) fn new(text: &SplashText, icon: Option<Pixels>, (letters, scale): (&mut dyn Lettering, f32)) -> Self {
        let mut base = sky(scale);
        code(&mut base, scale);

        if let Some(icon) = icon {
            base.image(&icon, ((MARGIN * scale) as i32, (ICON_TOP * scale) as i32), (ICON * scale) as u32);
        }

        let left = MARGIN + ICON + 20.0;
        let line = |text, font, size, y| Line { text, font, size, color: WHITE, x: left, y, to_the_left: false };
        letters.draw(&mut base, &line(text.name, Font::UiBold, 42.0, ICON_TOP - 4.0), scale);
        letters.draw(&mut base, &Line { color: SOFT, ..line(text.about, Font::Ui, 14.0, ICON_TOP + 50.0) }, scale);
        let version = Line { color: SOFT, x: WIDTH - MARGIN, to_the_left: true, ..line(text.version, Font::Ui, 12.0, HEIGHT - 42.0) };
        letters.draw(&mut base, &version, scale);
        Self { base, scale }
    }

    /// The picture with `note` at its bottom.
    pub(crate) fn with_note(&self, note: &str, letters: &mut dyn Lettering) -> Canvas {
        let mut canvas = self.base.clone();
        let line = Line { text: note, font: Font::Ui, size: 13.0, color: WHITE, x: MARGIN, y: HEIGHT - 43.0, to_the_left: false };
        letters.draw(&mut canvas, &line, self.scale);
        canvas
    }
}

fn sky(scale: f32) -> Canvas {
    let (width, height) = ((WIDTH * scale).round() as u32, (HEIGHT * scale).round() as u32);
    Canvas::painted(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let base = mix(TOP_LEFT, BOTTOM_RIGHT, u * 0.6 + v * 0.4);
        let lit = add(base, VIOLET, 0.45 * glow((u, v), (0.86, 0.08), 0.62));
        let lit = add(lit, TEAL, 0.24 * glow((u, v), (0.08, 1.1), 0.6));
        add(lit, BLUE, 0.16 * glow((u, v), (0.2, 0.4), 0.45))
    })
}

fn code(canvas: &mut Canvas, scale: f32) {
    for (row, (indent, words)) in CODE.iter().enumerate() {
        let mut x = CODE_LEFT + indent;
        // Brightest in the middle rows.
        let strength = 0.34 - 0.045 * (row as f32 - 3.5).abs();

        for (length, color) in *words {
            canvas.bar(Bar { x: x * scale, y: (CODE_TOP + row as f32 * CODE_STEP) * scale, w: length * scale, h: 7.0 * scale }, (*color, strength));
            x += length + 9.0;
        }
    }

    let edge = Bar { x: MARGIN * scale, y: (HEIGHT - 58.0) * scale, w: (WIDTH - 2.0 * MARGIN) * scale, h: scale.max(1.0) };
    canvas.bar(edge, (SOFT, 0.22));
}

fn mix(from: Rgb, to: Rgb, share: f32) -> Rgb {
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * share)
}

fn add(under: Rgb, light: Rgb, strength: f32) -> Rgb {
    std::array::from_fn(|channel| under[channel] + light[channel] * strength)
}

/// 1 in the centre of a light, fading to 0 at `radius` from it.
fn glow((u, v): (f32, f32), (cu, cv): (f32, f32), radius: f32) -> f32 {
    let distance = ((u - cu).hypot((v - cv) * HEIGHT / WIDTH) / radius).min(1.0);
    let fade = 1.0 - distance;
    fade * fade * (3.0 - 2.0 * fade)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Notes what is written, and marks the canvas where it starts.
    #[derive(Default)]
    struct Written(Vec<String>);

    impl Lettering for Written {
        fn draw(&mut self, canvas: &mut Canvas, line: &Line<'_>, scale: f32) {
            canvas.blend((line.x * scale) as i32, (line.y * scale) as i32, ([255.0, 0.0, 0.0], 1.0));
            self.0.push(line.text.to_string());
        }
    }

    const TEXT: SplashText = SplashText { name: "AIDE", about: "An IDE", version: "1.2.3" };

    #[test]
    fn the_picture_has_the_name_and_the_size_of_the_screen() {
        let mut letters = Written::default();
        let picture = SplashPicture::new(&TEXT, None, (&mut letters, 1.5));
        assert_eq!((picture.base.width, picture.base.height), (780, 450));
        assert_eq!(letters.0, ["AIDE", "An IDE", "1.2.3"]);
    }

    #[test]
    fn a_new_note_replaces_the_one_before() {
        let mut letters = Written::default();
        let picture = SplashPicture::new(&TEXT, None, (&mut letters, 1.0));
        let first = picture.with_note("Reading", &mut letters);
        assert_ne!(first, picture.base);
        assert_eq!(picture.with_note("Restoring", &mut letters), first, "both start from the clean picture");
    }

    #[test]
    fn lights_fade_from_their_centre() {
        assert_eq!(glow((0.5, 0.5), (0.5, 0.5), 0.3), 1.0);
        assert_eq!(glow((0.9, 0.5), (0.5, 0.5), 0.3), 0.0);
        assert!(glow((0.6, 0.5), (0.5, 0.5), 0.3) < 1.0);
    }
}
