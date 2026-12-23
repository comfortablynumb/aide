use aide_ui::{Font, TextMeasurer};
use glyphon::cosmic_text::fontdb;
use glyphon::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const MONO_FILES: &[&str] = &[
    "C:/Windows/Fonts/CascadiaMono.ttf",
    "C:/Windows/Fonts/consola.ttf",
    "/System/Library/Fonts/Menlo.ttc",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
];
const UI_FILES: &[&str] = &["C:/Windows/Fonts/segoeui.ttf", "/System/Library/Fonts/Helvetica.ttc", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];
/// The bold and italic faces of the UI fonts; one that is missing is
/// drawn with the regular face.
const UI_STYLE_FILES: &[&str] = &[
    "C:/Windows/Fonts/segoeuib.ttf",
    "C:/Windows/Fonts/segoeuii.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
];
/// Fonts asked for the symbols the others lack.
const FALLBACK_FILES: &[&str] = &["C:/Windows/Fonts/seguisym.ttf", "C:/Windows/Fonts/consolab.ttf", "/System/Library/Fonts/Apple Symbols.ttf"];
const MAX_WIDTH_ENTRIES: usize = 4096;

/// Font database and shaping state. Only a handful of font files are loaded
/// instead of scanning every system font, which saves startup time and RAM.
pub struct Fonts {
    pub system: FontSystem,
    mono_family: Option<String>,
    ui_family: Option<String>,
    widths: HashMap<(String, Font, u32), f32>,
}

pub type SharedFonts = Rc<RefCell<Fonts>>;

impl Fonts {
    pub fn load() -> SharedFonts {
        let mut db = fontdb::Database::new();
        let mono_family = load_first(&mut db, MONO_FILES);
        let ui_family = load_first(&mut db, UI_FILES);

        for path in UI_STYLE_FILES.iter().chain(FALLBACK_FILES) {
            let _ = db.load_font_file(path);
        }

        let system = if mono_family.is_some() && ui_family.is_some() { FontSystem::new_with_locale_and_db("en-US".to_string(), db) } else { FontSystem::new() };

        Rc::new(RefCell::new(Self { system, mono_family, ui_family, widths: HashMap::new() }))
    }

    fn measure(&mut self, text: &str, font: Font, size: f32) -> f32 {
        let key = (text.to_string(), font, size.to_bits());

        if let Some(width) = self.widths.get(&key) {
            return *width;
        }

        let width = self.shape_width(text, font, size);

        if self.widths.len() >= MAX_WIDTH_ENTRIES {
            self.widths.clear();
        }

        self.widths.insert(key, width);
        width
    }

    fn shape_width(&mut self, text: &str, font: Font, size: f32) -> f32 {
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, size * 1.3));
        buffer.set_size(None, None);
        let family = self.family_owned(font);
        let attrs = styled(font, Attrs::new().family(family.as_family()));
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        buffer.layout_runs().map(|run| run.line_w).fold(0.0, f32::max)
    }

    fn family_owned(&self, font: Font) -> OwnedFamily {
        match (font, &self.mono_family, &self.ui_family) {
            (Font::Mono, Some(name), _) => OwnedFamily::Name(name.clone()),
            (Font::Mono, None, _) => OwnedFamily::Monospace,
            (_, _, Some(name)) => OwnedFamily::Name(name.clone()),
            (_, _, None) => OwnedFamily::SansSerif,
        }
    }
}

impl crate::splash::Lettering for Fonts {
    fn draw(&mut self, canvas: &mut crate::canvas::Canvas, line: &crate::splash::Line<'_>, scale: f32) {
        let size = line.size * scale;
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, size * 1.3));
        buffer.set_size(None, None);
        let family = self.family_owned(line.font);
        let attrs = styled(line.font, Attrs::new().family(family.as_family()));
        buffer.set_text(line.text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        let width = buffer.layout_runs().map(|run| run.line_w).fold(0.0, f32::max);
        let left = (line.x * scale - if line.to_the_left { width } else { 0.0 }) as i32;
        let top = (line.y * scale) as i32;
        let mut glyphs = glyphon::SwashCache::new();
        buffer.draw(&mut self.system, &mut glyphs, glyphon::Color::rgb(255, 255, 255), |x, y, w, h, color| {
            for row in 0..h as i32 {
                for column in 0..w as i32 {
                    canvas.blend(left + x + column, top + y + row, (line.color, f32::from(color.a()) / 255.0));
                }
            }
        });
    }
}

/// `attrs` with the weight and slant of `font`.
pub(crate) fn styled(font: Font, attrs: Attrs<'_>) -> Attrs<'_> {
    match font {
        Font::UiBold => attrs.weight(glyphon::Weight::BOLD),
        Font::UiItalic => attrs.style(glyphon::Style::Italic),
        Font::Mono | Font::Ui => attrs,
    }
}

/// A family that does not borrow from [`Fonts`], so the font system can be
/// borrowed mutably while it is in use.
pub(crate) enum OwnedFamily {
    Name(String),
    Monospace,
    SansSerif,
}

impl OwnedFamily {
    pub(crate) fn as_family(&self) -> Family<'_> {
        match self {
            OwnedFamily::Name(name) => Family::Name(name),
            OwnedFamily::Monospace => Family::Monospace,
            OwnedFamily::SansSerif => Family::SansSerif,
        }
    }
}

impl Fonts {
    pub(crate) fn family(&self, font: Font) -> OwnedFamily {
        self.family_owned(font)
    }
}

fn load_first(db: &mut fontdb::Database, candidates: &[&str]) -> Option<String> {
    for path in candidates {
        let before = db.len();

        if db.load_font_file(path).is_err() || db.len() == before {
            continue;
        }

        let family = db.faces().last().and_then(|face| face.families.first()).map(|(name, _)| name.clone());

        if family.is_some() {
            return family;
        }
    }

    None
}

/// [`TextMeasurer`] backed by real font shaping.
pub struct FontMeasurer(pub SharedFonts);

impl TextMeasurer for FontMeasurer {
    fn mono_advance(&self, size: f32) -> f32 {
        self.0.borrow_mut().measure("0", Font::Mono, size)
    }

    fn text_width(&self, text: &str, font: Font, size: f32) -> f32 {
        if font == Font::Mono {
            return self.mono_advance(size) * text.chars().count() as f32;
        }

        self.0.borrow_mut().measure(text, font, size)
    }
}
