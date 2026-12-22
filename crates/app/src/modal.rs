//! The search popup and the Preferences dialog. With a window on screen
//! they are shown in a window of their own (the dialog window), which the
//! system moves anywhere. Without one (headless, screenshots, the tools
//! that drive the UI) they are drawn inside the IDE window, where they
//! are dragged by their title row.

use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{InputEvent, Point, Rect, Scene};

/// How much of a moved window must stay inside the IDE window, so that
/// its title bar can always be grabbed again.
const REACH: f32 = 80.0;
const TITLE_REACH: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    Popup,
    Prefs,
    Form,
}

/// What the dialog window has of its own, as the main window does: the
/// scene to hit-test, its size and the mouse over it.
#[derive(Default)]
pub struct DialogSurface {
    pub scene: Scene<Target>,
    pub size: Point,
    pointer: Option<Point>,
    pub(crate) hot: Option<Target>,
}

/// Where the popup and the dialog are shown.
#[derive(Default)]
pub struct ModalOffsets {
    popup: Point,
    prefs: Point,
    sheet: Point,
    /// The form dialog that is open (Run Configurations, Open).
    pub form: Option<crate::form::Form>,
    /// What closes when the question about unsaved changes is answered.
    pub(crate) leaving: Option<crate::unsaved::Leaving>,
    /// Where the mouse was at the last step of a drag.
    drag_from: Option<Point>,
    /// True when they are shown in the dialog window.
    pub detached: bool,
    pub surface: DialogSurface,
}

impl ModalOffsets {
    pub fn offset(&self, modal: Modal) -> Point {
        match modal {
            Modal::Popup => self.popup,
            Modal::Prefs => self.prefs,
            Modal::Form => self.sheet,
        }
    }

    fn offset_mut(&mut self, modal: Modal) -> &mut Point {
        match modal {
            Modal::Popup => &mut self.popup,
            Modal::Prefs => &mut self.prefs,
            Modal::Form => &mut self.sheet,
        }
    }

    pub fn start_drag(&mut self, position: Point) {
        self.drag_from = Some(position);
    }

    /// Moves `modal` by as much as the mouse moved since the last step.
    /// The offset never grows past the size of the window, so a window
    /// dragged against an edge comes back as soon as the mouse does.
    pub fn drag(&mut self, modal: Modal, (position, window): (Point, Point)) {
        let from = self.drag_from.replace(position).unwrap_or(position);
        let offset = self.offset_mut(modal);
        offset.x = (offset.x + position.x - from.x).clamp(-window.x, window.x);
        offset.y = (offset.y + position.y - from.y).clamp(-window.y, window.y);
    }

    pub fn end_drag(&mut self) {
        self.drag_from = None;
    }
}

/// `frame` moved by `offset`, pulled back so that part of its title bar
/// stays inside a window of size `window`.
pub fn place(frame: Rect, offset: Point, window: Point) -> Rect {
    let x = (frame.x + offset.x).clamp(REACH - frame.w, (window.x - REACH).max(REACH - frame.w));
    let y = (frame.y + offset.y).clamp(0.0, (window.y - TITLE_REACH).max(0.0));
    Rect::new(x.round(), y.round(), frame.w, frame.h)
}

impl Ide {
    /// Where a popup or dialog of the size of `centred` is drawn: filling
    /// the dialog window, or inside the IDE window where it was dragged.
    pub(crate) fn modal_frame(&self, modal: Modal, centred: Rect) -> Rect {
        match self.modals.detached {
            true => Rect::new(0.0, 0.0, centred.w, centred.h),
            false => place(centred, self.modals.offset(modal), self.size),
        }
    }

    /// Exchanges what belongs to the main window (scene, size, mouse)
    /// with the dialog window's, so that the same code serves both.
    pub(crate) fn swap_dialog(&mut self) {
        let surface = &mut self.modals.surface;
        std::mem::swap(&mut self.scene, &mut surface.scene);
        std::mem::swap(&mut self.size, &mut surface.size);
        std::mem::swap(&mut self.input.pointer, &mut surface.pointer);
        std::mem::swap(&mut self.input.hot, &mut surface.hot);
    }

    /// Mouse input of the dialog window.
    pub fn dialog_input(&mut self, event: InputEvent) {
        self.swap_dialog();
        self.handle_input(event);
        self.swap_dialog();
    }

    /// Title and size of what the dialog window should show now.
    pub fn dialog_spec(&self) -> Option<(String, Point)> {
        let title = match (&self.modals.form, &self.prefs, &self.popup) {
            (Some(form), ..) => form.title.as_str(),
            (None, Some(_), _) => "Preferences",
            (None, None, Some(popup)) => popup.title(),
            (None, None, None) => return None,
        };
        crate::paint::modal_size(self).filter(|_| self.modals.detached).map(|size| (title.to_string(), size))
    }

    /// The dialog window was closed.
    pub fn close_dialog(&mut self) {
        self.prefs = None;
        self.modals.form = None;
        self.close_popup();
        self.request_redraw();
    }

    /// Paints the popup or dialog inside the IDE window even when it has
    /// a window of its own: what screenshots and the UI tools work with.
    pub fn paint_whole(&mut self) {
        let detached = std::mem::take(&mut self.modals.detached);
        self.paint();
        self.modals.detached = detached;

        if detached {
            self.request_redraw();
        }
    }

    /// Follows the mouse while a title bar is held.
    pub(crate) fn drag_modal(&mut self, modal: Modal, position: Point) {
        self.modals.drag(modal, (position, self.size));
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_window_moves_and_stays_reachable() {
        let mut modals = ModalOffsets::default();
        let (frame, window) = (Rect::new(300.0, 100.0, 680.0, 400.0), Point::new(1280.0, 800.0));
        modals.start_drag(Point::new(500.0, 110.0));
        modals.drag(Modal::Popup, (Point::new(540.0, 150.0), window));
        modals.drag(Modal::Popup, (Point::new(560.0, 160.0), window));
        assert_eq!((modals.offset(Modal::Popup), modals.offset(Modal::Prefs)), (Point::new(60.0, 50.0), Point::new(0.0, 0.0)));
        assert_eq!(place(frame, modals.offset(Modal::Popup), window), Rect::new(360.0, 150.0, 680.0, 400.0));
        modals.drag(Modal::Popup, (Point::new(-4000.0, 4000.0), window));
        let placed = place(frame, modals.offset(Modal::Popup), window);
        assert_eq!((placed.x, placed.y), (REACH - 680.0, 800.0 - TITLE_REACH));
        assert_eq!(modals.offset(Modal::Popup), Point::new(-1280.0, 800.0));
        modals.end_drag();
        modals.drag(Modal::Popup, (Point::new(10.0, 10.0), window));
        assert_eq!(modals.offset(Modal::Popup), Point::new(-1280.0, 800.0), "a new drag starts where the mouse is");
    }
}
