use aide_ui::TextMeasurer;

/// Sizes used by layout and hit-testing, refreshed before every frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub code_size: f32,
    pub ui_size: f32,
    /// Width of one monospace cell.
    pub cell: f32,
    /// Height of one editor line.
    pub line: f32,
    /// Height of list rows, tabs and panel headers.
    pub row: f32,
}

impl Metrics {
    pub fn new(code_size: f32, measurer: &dyn TextMeasurer) -> Self {
        Self { code_size, ui_size: 13.0, cell: measurer.mono_advance(code_size).max(1.0), line: (code_size * 1.45).round(), row: 24.0 }
    }

    /// Vertical offset that centres text of `size` in a box of `height`.
    pub fn center(&self, height: f32, size: f32) -> f32 {
        ((height - (size * 1.3).round()) / 2.0).round()
    }
}
