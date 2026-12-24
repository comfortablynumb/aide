use crate::color::Color;
use crate::geometry::{Point, Rect};
use crate::picture::{DrawPicture, Picture};
use std::sync::Arc;

/// Paint order: popups cover the base layer, overlays cover popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    Base = 0,
    /// Lines kept at the top of the editor, over the text.
    Pinned = 1,
    /// Undocked tool windows, drawn over the editor.
    Floating = 2,
    Popup = 3,
    Overlay = 4,
    /// Tooltips, above dialogs and menus.
    Tooltip = 5,
}

impl Layer {
    pub const ALL: [Layer; 6] = [Layer::Base, Layer::Pinned, Layer::Floating, Layer::Popup, Layer::Overlay, Layer::Tooltip];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Mono,
    Ui,
    /// The UI font in bold and in italics, for rendered documents.
    UiBold,
    UiItalic,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawRect {
    pub layer: Layer,
    pub rect: Rect,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextSpan {
    pub text: String,
    pub color: Color,
}

/// One line of text, clipped to `clip`.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawText {
    pub layer: Layer,
    pub origin: Point,
    pub clip: Rect,
    pub font: Font,
    pub size: f32,
    pub spans: Vec<TextSpan>,
}

/// A clickable region. Later hits and higher layers win.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit<T> {
    pub layer: Layer,
    pub rect: Rect,
    pub target: T,
}

/// What an agent or a test sees of a widget: role, label and bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticNode {
    pub role: String,
    pub label: String,
    pub rect: Rect,
}

/// The display list of one frame, plus hit regions and semantics.
#[derive(Debug, Clone)]
pub struct Scene<T> {
    pub rects: Vec<DrawRect>,
    pub texts: Vec<DrawText>,
    /// Drawn over the rectangles and below the text of their layer.
    pub pictures: Vec<DrawPicture>,
    pub hits: Vec<Hit<T>>,
    pub nodes: Vec<SemanticNode>,
    /// The caret of what has the keyboard, where composed text goes.
    pub caret: Option<Rect>,
    layer: Layer,
}

impl<T> Default for Scene<T> {
    fn default() -> Self {
        Self { rects: Vec::new(), texts: Vec::new(), pictures: Vec::new(), hits: Vec::new(), nodes: Vec::new(), caret: None, layer: Layer::Base }
    }
}

impl<T: Clone> Scene<T> {
    pub fn clear(&mut self) {
        self.rects.clear();
        self.texts.clear();
        self.pictures.clear();
        self.hits.clear();
        self.nodes.clear();
        self.caret = None;
        self.layer = Layer::Base;
    }

    /// Selects the layer that following draw calls paint on.
    pub fn set_layer(&mut self, layer: Layer) {
        self.layer = layer;
    }

    pub fn rect(&mut self, rect: Rect, color: Color) {
        if !rect.is_empty() && color.a > 0 {
            self.rects.push(DrawRect { layer: self.layer, rect, color });
        }
    }

    /// Draws a picture over `rect`, cut to `clip`; `crisp` shows the
    /// pixels of an enlarged one as squares.
    pub fn picture(&mut self, (rect, clip): (Rect, Rect), picture: &Arc<Picture>, crisp: bool) {
        self.pictures.push(DrawPicture { layer: self.layer, rect, clip, picture: picture.clone(), crisp });
    }

    /// Draws a 1px frame just inside `rect`.
    pub fn frame(&mut self, rect: Rect, color: Color) {
        self.rect(Rect::new(rect.x, rect.y, rect.w, 1.0), color);
        self.rect(Rect::new(rect.x, rect.bottom() - 1.0, rect.w, 1.0), color);
        self.rect(Rect::new(rect.x, rect.y, 1.0, rect.h), color);
        self.rect(Rect::new(rect.right() - 1.0, rect.y, 1.0, rect.h), color);
    }

    pub fn text(&mut self, text: DrawTextSpec, spans: Vec<TextSpan>) {
        if spans.iter().all(|span| span.text.is_empty()) || text.clip.is_empty() {
            return;
        }

        self.texts.push(DrawText { layer: self.layer, origin: text.origin, clip: text.clip, font: text.font, size: text.size, spans });
    }

    /// Single-colour convenience over [`Scene::text`].
    pub fn label(&mut self, text: DrawTextSpec, content: &str, color: Color) {
        self.text(text, vec![TextSpan { text: content.to_string(), color }]);
    }

    pub fn hit(&mut self, rect: Rect, target: T) {
        self.hits.push(Hit { layer: self.layer, rect, target });
    }

    pub fn node(&mut self, role: &str, label: &str, rect: Rect) {
        self.nodes.push(SemanticNode { role: role.to_string(), label: label.to_string(), rect });
    }

    /// Topmost hit under `point`.
    pub fn hit_test(&self, point: Point) -> Option<&Hit<T>> {
        self.hits.iter().enumerate().filter(|(_, hit)| hit.rect.contains(point)).max_by_key(|(index, hit)| (hit.layer, *index)).map(|(_, hit)| hit)
    }
}

/// Placement of a text line: position, clip, font and size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawTextSpec {
    pub origin: Point,
    pub clip: Rect,
    pub font: Font,
    pub size: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_prefers_higher_layer_then_later_hit() {
        let mut scene: Scene<&str> = Scene::default();
        let area = Rect::new(0.0, 0.0, 10.0, 10.0);
        scene.hit(area, "first");
        scene.hit(area, "second");
        assert_eq!(scene.hit_test(Point::new(1.0, 1.0)).unwrap().target, "second");
        scene.set_layer(Layer::Popup);
        scene.hit(area, "popup");
        scene.set_layer(Layer::Base);
        scene.hit(area, "late base");
        assert_eq!(scene.hit_test(Point::new(1.0, 1.0)).unwrap().target, "popup");
        assert!(scene.hit_test(Point::new(50.0, 1.0)).is_none());
    }

    #[test]
    fn skips_invisible_primitives() {
        let mut scene: Scene<()> = Scene::default();
        scene.rect(Rect::new(0.0, 0.0, 0.0, 5.0), Color::rgb(1, 1, 1));
        scene.rect(Rect::new(0.0, 0.0, 5.0, 5.0), Color::rgba(1, 1, 1, 0));
        assert!(scene.rects.is_empty());
    }
}
