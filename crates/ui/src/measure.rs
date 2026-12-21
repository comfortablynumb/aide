use crate::scene::Font;

/// Text metrics supplied by the renderer, so layout code stays testable.
pub trait TextMeasurer {
    /// Advance of one cell of the monospace font at `size`.
    fn mono_advance(&self, size: f32) -> f32;
    /// Width of `text` in `font` at `size`.
    fn text_width(&self, text: &str, font: Font, size: f32) -> f32;
}

/// Deterministic metrics for tests and headless runs without a GPU.
#[derive(Debug, Clone, Copy)]
pub struct FixedMeasurer;

impl TextMeasurer for FixedMeasurer {
    fn mono_advance(&self, size: f32) -> f32 {
        (size * 0.6).round()
    }

    fn text_width(&self, text: &str, font: Font, size: f32) -> f32 {
        let per_char = match font {
            Font::Mono => self.mono_advance(size),
            Font::Ui | Font::UiBold | Font::UiItalic => (size * 0.55).round(),
        };
        text.chars().count() as f32 * per_char
    }
}
