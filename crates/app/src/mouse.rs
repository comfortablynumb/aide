//! What the mouse does over the text of the editor besides placing the
//! caret: the scroll bar, scrolling sideways, zooming and dropped files.

use crate::ide::{Focus, Ide};
use crate::target::Target;
use aide_text::RopeExt;
use aide_ui::{Point, Rect};
use std::ops::RangeInclusive;

/// The sizes the code can be zoomed to.
const CODE_SIZES: RangeInclusive<f32> = 6.0..=48.0;
const SMALLEST_THUMB: f32 = 24.0;
/// While text is selected past an edge the view scrolls this often.
const DRAG_SCROLL_MS: u64 = 40;

/// The part of a scroll bar that is dragged, in `track`: where it is for
/// `first` of `total` lines when `visible` fit. `None` when all fit.
pub(crate) fn thumb(track: Rect, (first, visible, total): (usize, usize, usize)) -> Option<Rect> {
    if total <= visible {
        return None;
    }

    let height = (track.h * visible as f32 / total as f32).max(SMALLEST_THUMB).min(track.h);
    let y = track.y + (track.h - height) * first as f32 / (total - visible) as f32;
    Some(Rect::new(track.x, y, track.w, height))
}

/// The first line in view when the top of the thumb is at `y`.
fn line_at(track: Rect, (thumb, y): (Rect, f32), hidden: usize) -> usize {
    let room = (track.h - thumb.h).max(1.0);
    (((y - track.y) / room).clamp(0.0, 1.0) * hidden as f32).round() as usize
}

impl Ide {
    /// The lines of the active editor as its scroll bar shows them.
    pub(crate) fn scroll_extent(&self) -> Option<(usize, usize, usize)> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let rows = document.rope().line_count() - view.folds.hidden();
        Some((view.folds.row_of(view.scroll_line), view.visible_lines, rows + view.visible_lines.saturating_sub(1)))
    }

    fn scroll_track(&self) -> Rect {
        let area = self.geometry.editor_area;
        let width = crate::paint::SCROLLBAR_WIDTH;
        Rect::new(area.right() - width, area.y, width, area.h)
    }

    /// A press on the scroll bar: on its thumb it takes hold of it,
    /// elsewhere the thumb comes to the mouse.
    pub(crate) fn press_scrollbar(&mut self, position: Point) {
        let track = self.scroll_track();
        let Some(thumb) = self.scroll_extent().and_then(|extent| thumb(track, extent)) else {
            return;
        };
        self.focus = Focus::Editor;
        self.input.grab = if thumb.contains(position) { position.y - thumb.y } else { thumb.h / 2.0 };
        self.input.dragging = Some(Target::Scrollbar);
        self.drag_scrollbar(position);
    }

    pub(crate) fn drag_scrollbar(&mut self, position: Point) {
        let track = self.scroll_track();
        let Some((extent, thumb)) = self.scroll_extent().and_then(|extent| Some((extent, thumb(track, extent)?))) else {
            return;
        };
        let line = line_at(track, (thumb, position.y - self.input.grab), extent.2 - extent.1);

        if let Some((document, view)) = self.editors.active_pair_mut() {
            view.scroll_to(view.folds.line_of_row(line), document.rope());
        }
    }

    /// The wheel turned sideways over an editor.
    pub(crate) fn scroll_sideways(&mut self, position: Point, delta: isize) {
        let target = self.target_at(position);

        if target == Some(Target::PictureArea) {
            return self.pan_picture(delta, 0);
        }

        let index = match target {
            Some(Target::EditorText | Target::Gutter(_) | Target::ChangeMark(_)) => self.editors.active,
            Some(Target::OtherPane) => self.editors.split.map(|split| split.other),
            _ => None,
        };

        if let Some((document, view)) = index.and_then(|index| self.editors.pair_mut(index)) {
            view.scroll_columns(delta, document.rope());
        }
    }

    /// Wraps the lines of the active tab, or stops it. Returns whether
    /// they are wrapped now.
    pub fn toggle_word_wrap(&mut self) -> Option<bool> {
        let (document, view) = self.editors.active_pair_mut()?;
        let wraps = !view.wrap_choice.unwrap_or(document.settings.word_wrap);
        view.wrap_choice = Some(wraps);
        self.set_status(if wraps { "Word wrap on" } else { "Word wrap off" });
        self.request_redraw();
        Some(wraps)
    }

    /// Makes the code (or the picture in view) larger or smaller, for this window; `None` returns
    /// to the size of the settings.
    pub fn zoom(&mut self, steps: Option<f32>) {
        if self.zoom_picture(steps) {
            return;
        }

        self.input.zoom = steps.map_or(0.0, |steps| self.input.zoom + steps);
        let size = self.code_size();
        self.input.zoom = if self.input.zoom == 0.0 { 0.0 } else { size - self.configured_code_size() };
        self.set_status(format!("Code size {size}"));
        self.request_redraw();
    }

    fn configured_code_size(&self) -> f32 {
        self.editors.active_document().map_or(14.0, |document| document.settings.font_size)
    }

    /// The size the code is drawn in: the one of the settings, zoomed.
    pub(crate) fn code_size(&self) -> f32 {
        let size = self.configured_code_size();

        if self.input.zoom == 0.0 {
            return size;
        }

        (size + self.input.zoom).clamp(*CODE_SIZES.start(), *CODE_SIZES.end())
    }

    /// Keeps scrolling while the mouse is held past the edge of the text
    /// it selects. Returns how soon to look again.
    pub(crate) fn drag_scroll(&mut self) -> Option<u64> {
        let (dragging, position) = (self.input.dragging.as_ref()?, self.input.pointer?);
        let text = self.geometry.editor_text;
        let past = position.y < text.y || position.y > text.bottom();

        if *dragging != Target::EditorText || !past {
            return None;
        }

        let now = self.services.clock.now_ms();

        if now.saturating_sub(self.input.drag_scrolled_ms) >= DRAG_SCROLL_MS {
            self.input.drag_scrolled_ms = now;
            self.drag_selection(position);
        }

        Some(DRAG_SCROLL_MS)
    }

    /// Selects up to the character under the mouse.
    pub(crate) fn drag_selection(&mut self, position: Point) {
        if let Some((from, to)) = self.input.corner.zip(self.editor_corner_at(position)) {
            self.edit(aide_editor::EditorAction::SelectRectangle { from, to });
        } else if let Some(offset) = self.editor_offset_at(position) {
            self.edit(aide_editor::EditorAction::SetCursor { offset, extend: true });
        }
    }

    /// Something was dropped on the window: a folder opens as a project,
    /// a file in a tab.
    pub(crate) fn drop_path(&mut self, path: &str) {
        let path = aide_workspace::normalize_path(path);
        let done = match self.is_folder(&path) {
            true => self.open_project(&path).map(|_| ()),
            false => self.open_file(&path).map(|_| self.agent.page.shown = false).map_err(|error| error.to_string()),
        };

        if let Err(error) = done {
            self.set_status(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Modifiers, MouseButton};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.txt", &"some text\n".repeat(400)).with_file("/w/b.txt", "b\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide.paint();
        ide
    }

    fn first_line(ide: &Ide) -> usize {
        ide.editors.active_view().unwrap().scroll_line
    }

    #[test]
    fn the_scroll_bar_is_pressed_and_dragged() {
        let mut ide = ide();
        let track = ide.scroll_track();
        let at = |y: f32| Point::new(track.x + 5.0, y);
        ide.handle_input(InputEvent::MouseDown { position: at(track.bottom() - 1.0), button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        assert_eq!(first_line(&ide), 400, "the end of the file");
        ide.handle_input(InputEvent::MouseMove { position: at(track.y - 50.0) });
        assert_eq!(first_line(&ide), 0);
        ide.handle_input(InputEvent::MouseUp { position: at(track.y), button: MouseButton::Left });
        ide.handle_input(InputEvent::MouseMove { position: at(track.bottom()) });
        assert_eq!(first_line(&ide), 0, "let go of");
    }

    #[test]
    fn zooming_changes_the_size_of_the_code_only() {
        let mut ide = ide();
        ide.handle_input(InputEvent::Zoom(2.0));
        assert_eq!(ide.code_size(), 16.0);
        ide.zoom(Some(500.0));
        assert_eq!(ide.code_size(), 48.0);
        ide.zoom(Some(-1.0));
        assert_eq!(ide.code_size(), 47.0, "the limit is where it stops");
        ide.zoom(None);
        assert_eq!(ide.code_size(), 14.0);
    }

    #[test]
    fn a_dropped_file_opens_in_a_tab() {
        let mut ide = ide();
        ide.handle_input(InputEvent::DropFile("/w/b.txt".into()));
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/b.txt"));
    }

    #[test]
    fn holding_the_mouse_below_the_text_keeps_scrolling() {
        let mut ide = ide();
        let text = ide.geometry.editor_text;
        let start = Point::new(text.x + 20.0, text.y + 30.0);
        ide.handle_input(InputEvent::MouseDown { position: start, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        ide.handle_input(InputEvent::MouseMove { position: Point::new(start.x, text.bottom() + 30.0) });
        let before = first_line(&ide);
        ide.input.drag_scrolled_ms = 0;
        ide.drag_scroll();
        assert!(first_line(&ide) > before);
        ide.handle_input(InputEvent::MouseUp { position: start, button: MouseButton::Left });
        assert_eq!(ide.drag_scroll(), None);
    }

    #[test]
    fn the_middle_button_closes_a_tab() {
        let mut ide = ide();
        ide.open_file("/w/b.txt").unwrap();
        ide.paint();

        for wanted in [Target::Tab(1), Target::TabClose(0)] {
            let rect = ide.scene.hits.iter().rev().find(|hit| hit.target == wanted).map(|hit| hit.rect).unwrap();
            let position = Point::new(rect.x + 2.0, rect.y + rect.h / 2.0);
            assert_eq!(ide.target_at(position), Some(wanted));
            ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Middle, clicks: 1, modifiers: Modifiers::NONE });
            ide.paint();
        }

        assert!(ide.editors.tabs.is_empty());
    }

    #[test]
    fn wrapped_lines_are_drawn_on_rows_and_clicked_there() {
        let fs = MemoryFs::new().with_file("/w/a.txt", &format!("{}\nlast\n", "word ".repeat(100)));
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide.paint();
        let second = |ide: &Ide| ide.scene.hits.iter().find(|hit| hit.target == Target::Gutter(1)).map(|hit| hit.rect.y).unwrap();
        let unwrapped = second(&ide);
        assert_eq!(ide.toggle_word_wrap(), Some(true));
        ide.paint();
        let view = ide.editors.active_view().unwrap();
        let rows = view.rows_of(ide.editors.active_document().unwrap().rope(), 0);
        assert!(rows.count() > 2, "{rows:?}");
        assert_eq!(second(&ide), unwrapped + (rows.count() - 1) as f32 * ide.metrics.line);
        let text = ide.geometry.editor_text;
        let position = Point::new(text.x + 2.0 * ide.metrics.cell, text.y + 1.5 * ide.metrics.line);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        assert_eq!(ide.editors.active_view().unwrap().selections.primary().head, rows.row(1).chars.start + 2);
        ide.paint();
        assert_eq!(ide.scene.caret.map(|caret| caret.y), Some(text.y + ide.metrics.line + 1.0));
        ide.edit(aide_editor::EditorAction::Move { motion: aide_editor::Motion::Down, extend: false });
        assert_eq!(ide.editors.active_view().unwrap().selections.primary().head, rows.row(2).chars.start + 2, "Down goes to the next row");
    }

    #[test]
    fn dragging_with_alt_selects_a_rectangle() {
        let mut ide = ide();
        let text = ide.geometry.editor_text;
        let at = |ide: &Ide, line: f32, cell: f32| Point::new(text.x + cell * ide.metrics.cell, text.y + (line + 0.5) * ide.metrics.line);
        let (from, to) = (at(&ide, 1.0, 2.0), at(&ide, 3.0, 4.0));
        ide.handle_input(InputEvent::MouseDown { position: from, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::ALT });
        ide.handle_input(InputEvent::MouseMove { position: to });
        ide.handle_input(InputEvent::MouseUp { position: to, button: MouseButton::Left });
        let items = ide.editors.active_view().unwrap().selections.items().to_vec();
        assert_eq!(items.iter().map(|item| (item.start(), item.end())).collect::<Vec<_>>(), [(12, 14), (22, 24), (32, 34)]);
        ide.handle_input(InputEvent::MouseDown { position: from, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        ide.handle_input(InputEvent::MouseMove { position: to });
        assert_eq!(ide.editors.active_view().unwrap().selections.len(), 1);
    }
}
