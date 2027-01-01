use crate::metrics::Metrics;
use crate::target::Target;
use aide_ui::{Color, DrawTextSpec, Font, Point, Rect, Scene, TextMeasurer, TextSpan, Theme};

/// Drawing helpers shared by every paint module.
pub(crate) struct Painter<'a> {
    pub scene: &'a mut Scene<Target>,
    pub theme: &'a Theme,
    pub metrics: Metrics,
    pub measurer: &'a dyn TextMeasurer,
    /// The widget under the mouse.
    pub hot: Option<&'a Target>,
    /// The widget the mouse button is held on.
    pub pressed: Option<&'a Target>,
}

impl Painter<'_> {
    pub fn fill(&mut self, rect: Rect, color: Color) {
        self.scene.rect(rect, color);
    }

    pub fn ui_width(&self, text: &str) -> f32 {
        self.measurer.text_width(text, Font::Ui, self.metrics.ui_size)
    }

    /// UI text vertically centred in `row`, starting at `x`, clipped to `row`.
    pub fn ui_text(&mut self, row: Rect, x: f32, text: &str, color: Color) {
        self.cut_text((row, row), x, text, color);
    }

    /// The same for a row that is only in view as far as `shown`.
    pub fn cut_text(&mut self, (row, shown): (Rect, Rect), x: f32, text: &str, color: Color) {
        let size = self.metrics.ui_size;
        let origin = Point::new(x, row.y + self.metrics.center(row.h, size));
        self.scene.label(DrawTextSpec { origin, clip: shown, font: Font::Ui, size }, text, color);
    }

    /// UI text centred horizontally and vertically in `rect`.
    pub fn ui_text_centered(&mut self, rect: Rect, text: &str, color: Color) {
        let x = rect.x + ((rect.w - self.ui_width(text)) / 2.0).max(0.0).round();
        self.ui_text(rect, x, text, color);
    }

    /// One line of monospace spans at `origin`, clipped to `clip`.
    pub fn code_line(&mut self, origin: Point, clip: Rect, spans: Vec<TextSpan>) {
        let size = self.metrics.code_size;
        let origin = Point::new(origin.x, origin.y + self.metrics.center(self.metrics.line, size));
        self.scene.text(DrawTextSpec { origin, clip, font: Font::Mono, size }, spans);
    }

    /// A filled circle, built from one-pixel rows.
    pub fn disc(&mut self, center: Point, radius: f32, color: Color) {
        let rows = (radius * 2.0).round() as i32;

        for row in 0..rows {
            let dy = row as f32 + 0.5 - radius;
            let half = (radius * radius - dy * dy).max(0.0).sqrt().round();
            self.scene.rect(Rect::new(center.x - half, center.y - radius + row as f32, half * 2.0, 1.0), color);
        }
    }

    /// Lightens `rect` while the mouse is on `target` and darkens it while
    /// the button is held there. Rectangles are drawn under the text of
    /// their layer, so labels stay readable.
    pub fn highlight(&mut self, rect: Rect, target: &Target) {
        if self.pressed == Some(target) {
            self.scene.rect(rect, self.theme.pressed);
        } else if self.hot == Some(target) {
            self.scene.rect(rect, self.theme.hot);
        }
    }

    /// A clickable widget: hit region plus a semantic node for agents.
    pub fn widget(&mut self, rect: Rect, target: Target, role: &str, label: &str) {
        self.highlight(rect, &target);
        self.scene.hit(rect, target);
        self.scene.node(role, label, rect);
    }
}
