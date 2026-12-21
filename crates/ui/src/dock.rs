use crate::geometry::Rect;
use serde::{Deserialize, Serialize};

/// Width of the icon stripes at the window edges.
pub const STRIPE_WIDTH: f32 = 40.0;
const TOOLBAR_HEIGHT: f32 = 40.0;
const STATUS_HEIGHT: f32 = 24.0;
const MIN_PANEL: f32 = 120.0;
const MIN_CENTER: f32 = 200.0;
/// What a maximized bottom panel leaves of the editor: its tab bar.
const TABS_HEIGHT: f32 = 34.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockSide {
    Left,
    Right,
    Bottom,
}

impl DockSide {
    pub const ALL: [DockSide; 3] = [DockSide::Left, DockSide::Right, DockSide::Bottom];
}

/// The tool windows docked on one side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockArea {
    /// Tool window ids in stripe order.
    pub windows: Vec<String>,
    /// Id of the window shown when the area is open.
    pub active: Option<String>,
    pub size: f32,
    pub open: bool,
    /// Undocked: drawn over the editor instead of taking room from it.
    #[serde(default)]
    pub overlay: bool,
    /// Hides when the keyboard goes back to the editor.
    #[serde(default)]
    pub auto_hide: bool,
    /// Takes all the room there is instead of its own size (bottom).
    #[serde(default)]
    pub maximized: bool,
}

impl DockArea {
    fn new(size: f32) -> Self {
        Self { windows: Vec::new(), active: None, size, open: false, overlay: false, auto_hide: false, maximized: false }
    }

    /// The window currently visible in this area, if any.
    pub fn visible(&self) -> Option<&str> {
        self.active.as_deref().filter(|_| self.open)
    }
}

/// Rectangles of every fixed part of the window for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DockRects {
    pub toolbar: Rect,
    pub status_bar: Rect,
    pub left_stripe: Rect,
    pub right_stripe: Rect,
    pub left: Option<Rect>,
    pub right: Option<Rect>,
    pub bottom: Option<Rect>,
    pub center: Rect,
}

impl DockRects {
    pub fn panel(&self, side: DockSide) -> Option<Rect> {
        match side {
            DockSide::Left => self.left,
            DockSide::Right => self.right,
            DockSide::Bottom => self.bottom,
        }
    }
}

/// Docking: a central editor area with tool windows docked
/// left, right and bottom behind icon stripes. Saved per project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockLayout {
    pub left: DockArea,
    pub right: DockArea,
    pub bottom: DockArea,
    /// Open state saved while distraction-free mode hides everything.
    #[serde(default)]
    hidden_state: Option<[bool; 3]>,
}

/// Cuts a panel off `rest`; an undocked area leaves `rest` as it was.
fn take(rest: &mut Rect, area: &DockArea, cut: impl FnOnce(&mut Rect) -> Rect) -> Rect {
    let mut scratch = *rest;
    cut(if area.overlay { &mut scratch } else { rest })
}

impl Default for DockLayout {
    fn default() -> Self {
        Self { left: DockArea::new(280.0), right: DockArea::new(360.0), bottom: DockArea::new(240.0), hidden_state: None }
    }
}

impl DockLayout {
    pub fn area(&self, side: DockSide) -> &DockArea {
        match side {
            DockSide::Left => &self.left,
            DockSide::Right => &self.right,
            DockSide::Bottom => &self.bottom,
        }
    }

    pub fn area_mut(&mut self, side: DockSide) -> &mut DockArea {
        match side {
            DockSide::Left => &mut self.left,
            DockSide::Right => &mut self.right,
            DockSide::Bottom => &mut self.bottom,
        }
    }

    /// Registers a tool window on `side` unless it is already docked.
    pub fn register(&mut self, id: &str, side: DockSide) {
        if self.side_of(id).is_some() {
            return;
        }

        let area = self.area_mut(side);
        area.windows.push(id.to_string());
        area.active.get_or_insert_with(|| id.to_string());
    }

    /// Removes a tool window that no longer exists (from a stored layout).
    pub fn unregister(&mut self, id: &str) {
        for side in DockSide::ALL {
            let area = self.area_mut(side);
            area.windows.retain(|window| window != id);

            if area.active.as_deref() == Some(id) {
                area.active = area.windows.first().cloned();
            }
        }
    }

    pub fn side_of(&self, id: &str) -> Option<DockSide> {
        DockSide::ALL.into_iter().find(|side| self.area(*side).windows.iter().any(|window| window == id))
    }

    pub fn is_visible(&self, id: &str) -> bool {
        DockSide::ALL.into_iter().any(|side| self.area(side).visible() == Some(id))
    }

    /// Opens the window's area with that window in front.
    pub fn show(&mut self, id: &str) {
        if let Some(side) = self.side_of(id) {
            self.hidden_state = None;
            let area = self.area_mut(side);
            area.active = Some(id.to_string());
            area.open = true;
        }
    }

    pub fn hide(&mut self, id: &str) {
        if let Some(side) = self.side_of(id) {
            let area = self.area_mut(side);

            if area.active.as_deref() == Some(id) {
                area.open = false;
            }
        }
    }

    /// Closes the areas that hide on their own; true if any was open.
    pub fn hide_auto_hidden(&mut self) -> bool {
        let mut hidden = false;

        for side in DockSide::ALL {
            let area = self.area_mut(side);
            hidden |= area.auto_hide && area.open;
            area.open &= !area.auto_hide;
        }

        hidden
    }

    /// Stripe button behaviour: show the window, or hide it when in front.
    pub fn toggle(&mut self, id: &str) {
        if self.is_visible(id) {
            self.hide(id);
        } else {
            self.show(id);
        }
    }

    /// Re-docks a tool window on another side, keeping it visible if it was.
    pub fn move_to(&mut self, id: &str, side: DockSide) {
        let Some(current) = self.side_of(id) else {
            return;
        };
        let was_visible = self.is_visible(id);
        let source = self.area_mut(current);
        source.windows.retain(|window| window != id);

        if source.active.as_deref() == Some(id) {
            source.active = source.windows.first().cloned();
            source.open = false;
        }

        self.area_mut(side).windows.push(id.to_string());

        if was_visible {
            self.show(id);
        }
    }

    /// Gives the panel of `side` a size of its own, which ends its
    /// being maximized.
    pub fn resize(&mut self, side: DockSide, size: f32) {
        let area = self.area_mut(side);
        area.size = size.max(MIN_PANEL);
        area.maximized = false;
    }

    /// Makes the bottom panel as tall as the window allows, or gives it
    /// its own height back. Returns whether it is maximized now.
    pub fn toggle_maximized(&mut self) -> bool {
        self.bottom.maximized = !self.bottom.maximized;
        self.bottom.maximized
    }

    /// Hides every tool window with one command and restores them exactly.
    pub fn toggle_distraction_free(&mut self) {
        match self.hidden_state.take() {
            Some(open) => {
                for (side, was_open) in DockSide::ALL.into_iter().zip(open) {
                    self.area_mut(side).open = was_open;
                }
            }
            None => {
                self.hidden_state = Some(DockSide::ALL.map(|side| self.area(side).open));

                for side in DockSide::ALL {
                    self.area_mut(side).open = false;
                }
            }
        }
    }

    pub fn is_distraction_free(&self) -> bool {
        self.hidden_state.is_some()
    }

    /// Splits the window into toolbar, stripes, panels, editor and status bar.
    pub fn compute(&self, window: Rect) -> DockRects {
        let mut rest = window;
        let toolbar = rest.take_top(TOOLBAR_HEIGHT);
        let status_bar = rest.take_bottom(STATUS_HEIGHT);
        let left_stripe = rest.take_left(STRIPE_WIDTH);
        let right_stripe = rest.take_right(STRIPE_WIDTH);
        // Maximized, the bottom panel leaves the editor only its tabs.
        let (limit, wanted) = if self.bottom.maximized { (rest.h - TABS_HEIGHT, f32::MAX) } else { (rest.h - MIN_CENTER, self.bottom.size) };
        let bottom_size = wanted.min(limit.max(MIN_PANEL));
        let bottom = self.bottom.visible().map(|_| take(&mut rest, &self.bottom, |rest| rest.take_bottom(bottom_size)));
        let side_limit = ((rest.w - MIN_CENTER) / 2.0).max(MIN_PANEL);
        let left = self.left.visible().map(|_| take(&mut rest, &self.left, |rest| rest.take_left(self.left.size.min(side_limit))));
        let right = self.right.visible().map(|_| take(&mut rest, &self.right, |rest| rest.take_right(self.right.size.min(side_limit))));

        DockRects { toolbar, status_bar, left_stripe, right_stripe, left, right, bottom, center: rest }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> DockLayout {
        let mut layout = DockLayout::default();
        layout.register("project", DockSide::Left);
        layout.register("structure", DockSide::Left);
        layout.register("agent", DockSide::Right);
        layout.register("run", DockSide::Bottom);
        layout.register("problems", DockSide::Bottom);
        layout
    }

    #[test]
    fn the_bottom_panel_is_maximized_until_it_is_resized() {
        let mut layout = layout();
        layout.show("run");
        let window = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let own = layout.compute(window).bottom.unwrap().h;
        assert!(layout.toggle_maximized());
        let rects = layout.compute(window);
        assert_eq!((rects.bottom.unwrap().h, rects.center.h), (800.0 - TOOLBAR_HEIGHT - STATUS_HEIGHT - TABS_HEIGHT, TABS_HEIGHT));
        assert!(!layout.toggle_maximized());
        assert_eq!(layout.compute(window).bottom.unwrap().h, own, "its own height is kept");
        layout.toggle_maximized();
        layout.resize(DockSide::Bottom, 300.0);
        assert_eq!((layout.area(DockSide::Bottom).maximized, layout.compute(window).bottom.unwrap().h), (false, 300.0));
        layout.resize(DockSide::Bottom, 5000.0);
        assert_eq!(layout.compute(window).center.h, MIN_CENTER, "dragging leaves room for the editor");
    }
    #[test]
    fn toggling_shows_one_window_per_side() {
        let mut layout = layout();
        layout.toggle("project");
        assert!(layout.is_visible("project"));
        layout.toggle("structure");
        assert!(layout.is_visible("structure") && !layout.is_visible("project"));
        layout.toggle("structure");
        assert!(!layout.is_visible("structure"));
    }

    #[test]
    fn computes_non_overlapping_rects() {
        let mut layout = layout();
        layout.show("project");
        layout.show("run");
        let rects = layout.compute(Rect::new(0.0, 0.0, 1280.0, 800.0));
        let (left, bottom) = (rects.left.unwrap(), rects.bottom.unwrap());
        assert!(rects.right.is_none());
        assert_eq!(left.w, 280.0);
        assert_eq!(bottom.bottom(), rects.status_bar.y);
        assert_eq!(left.bottom(), bottom.y);
        assert_eq!(rects.center.x, left.right());
        assert_eq!(rects.center.right(), rects.right_stripe.x);
        assert_eq!(rects.center.y, rects.toolbar.bottom());
    }

    #[test]
    fn panels_shrink_on_small_windows() {
        let mut layout = layout();
        layout.show("project");
        layout.show("agent");
        let rects = layout.compute(Rect::new(0.0, 0.0, 600.0, 400.0));
        assert!(rects.center.w >= 200.0 - 0.1);
    }

    #[test]
    fn distraction_free_restores_exactly() {
        let mut layout = layout();
        layout.show("project");
        layout.show("problems");
        let before = layout.clone();
        layout.toggle_distraction_free();
        assert!(!layout.is_visible("project") && !layout.is_visible("problems"));
        assert!(layout.is_distraction_free());
        layout.toggle_distraction_free();
        assert_eq!(layout, before);
    }

    #[test]
    fn moves_windows_between_sides() {
        let mut layout = layout();
        layout.show("run");
        layout.move_to("run", DockSide::Right);
        assert_eq!(layout.side_of("run"), Some(DockSide::Right));
        assert!(layout.is_visible("run"));
        assert_eq!(layout.bottom.active.as_deref(), Some("problems"));
        assert!(!layout.bottom.open);
    }

    #[test]
    fn an_undocked_area_floats_over_the_center_and_auto_hide_closes() {
        let mut layout = DockLayout::default();
        layout.register("run", DockSide::Bottom);
        layout.show("run");
        let window = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let docked = layout.compute(window);
        layout.area_mut(DockSide::Bottom).overlay = true;
        let floating = layout.compute(window);
        assert_eq!(floating.bottom, docked.bottom);
        assert_eq!(floating.center.h, docked.center.h + docked.bottom.unwrap().h);
        assert!(!layout.hide_auto_hidden());
        layout.area_mut(DockSide::Bottom).auto_hide = true;
        assert!(layout.hide_auto_hidden() && !layout.is_visible("run"));
    }
}
