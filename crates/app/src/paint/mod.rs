//! Builds the display list of a frame from the IDE state.

mod agent;
mod assist;
mod compare;
mod conflicts;
mod debug;
mod debug_low;
mod drag;
mod editor;
mod form;
mod git;
mod git_diff;
mod git_log;
mod github;
mod gutter;
mod highlights;
mod icons;
mod markdown;
mod menu;
mod merge;
mod notice_bar;
mod outline;
mod painter;
mod panel;
mod pictures;
mod popup;
mod prefs;
mod preview;
mod profile;
mod scrollbar;
mod search;
mod shell;
mod shell_tabs;
mod shortcuts;
mod tabs;
mod term;
mod test_list;
mod text_field;
mod tooltip;
mod tree;
mod welcome;

use crate::ide::Ide;
use crate::metrics::Metrics;
use aide_editor::Wrap;
use aide_ui::Rect;
pub(crate) use editor::SCROLLBAR_WIDTH;
use painter::Painter;
pub(crate) use text_field::{message_rows, scroll_of};

pub(crate) const TAB_BAR_HEIGHT: f32 = 34.0;

/// Size of the open popup or dialog.
pub(crate) fn modal_size(ide: &Ide) -> Option<aide_ui::Point> {
    match (&ide.modals.form, &ide.prefs, &ide.popup) {
        (Some(form), ..) => Some(form::size(ide, form)),
        (None, Some(_), _) => Some(prefs::size(ide)),
        (None, None, Some(popup)) => Some(popup::size(ide, popup)),
        (None, None, None) => None,
    }
}

impl Ide {
    /// Lays out the window and rebuilds the scene.
    pub fn paint(&mut self) {
        let started = self.timer();
        self.paint_scene();
        self.timed("frame.paint", started);
    }

    fn paint_scene(&mut self) {
        let measurer = self.measurer.clone();
        self.metrics = Metrics::new(self.code_size(), measurer.as_ref());
        let mut laps = self.laps();
        self.lay_out();
        // Another file may be shown now, or another part of it.
        self.refresh_link();
        laps.lap("paint.layout");
        self.refresh_entries();
        laps.lap("paint.run_markers");
        let mut scene = std::mem::take(&mut self.scene);
        scene.clear();
        let (hot, pressed) = (self.input.hot.clone(), self.input.pressed.clone());
        let (hot, pressed) = (hot.as_ref(), pressed.as_ref());
        let mut painter = Painter { scene: &mut scene, theme: &self.theme, metrics: self.metrics, measurer: measurer.as_ref(), hot, pressed };
        shell::paint(self, &mut painter);
        laps.lap("paint.shell");
        painter.scene.set_layer(self.side_layer(aide_ui::DockSide::Left));
        tree::paint(self, &mut painter);
        laps.lap("paint.tree");
        painter.scene.set_layer(aide_ui::Layer::Base);
        tabs::paint(self, &mut painter);

        self.paint_center(&mut painter);
        notice_bar::paint_trust(self, &mut painter);
        laps.lap("paint.editor");
        painter.scene.set_layer(self.side_layer(aide_ui::DockSide::Bottom));
        panel::paint(self, &mut painter);
        laps.lap("paint.panel");
        painter.scene.set_layer(aide_ui::Layer::Base);
        shell::paint_splitters(self, &mut painter);
        self.paint_floating(&mut painter);
        laps.lap("paint.floating");
        self.scene = scene;
        self.record_laps(laps);

        // What is under the mouse can change without the mouse moving
        // (a popup opened, a list scrolled): one more frame shows it.
        if self.refresh_hot() {
            self.request_redraw();
        }
    }

    /// The room of the tabs: the Agent page, two compared texts, a merge,
    /// or the editors.
    fn paint_center(&self, painter: &mut Painter) {
        if self.profile.page.shown {
            return profile::paint(self, painter);
        }

        match (self.agent.page.shown, self.editors.compare.shown, self.merge_shown()) {
            (true, ..) => agent::paint(self, painter),
            (_, true, _) => compare::paint(self, painter),
            (.., Some(view)) => merge::paint(painter, view),
            _ => editor::paint(self, painter),
        }

        notice_bar::paint_disk(self, painter);
        conflicts::paint_bar(self, painter);
        outline::paint_bar(self, painter);
    }

    /// What floats over the window: completion, popup, menu, dialog, tip.
    fn paint_floating(&self, painter: &mut Painter) {
        assist::paint(self, painter);
        drag::paint(self, painter);

        if !self.modals.detached {
            popup::paint(self, painter);
        }

        menu::paint(self, painter);

        if !self.modals.detached {
            prefs::paint(self, painter);
            form::paint(self, painter);
        }

        tooltip::paint(self, painter);
        self.paint_composing(painter);
    }

    /// The text being composed, underlined, over what follows the caret.
    fn paint_composing(&self, painter: &mut Painter) {
        let Some(caret) = painter.scene.caret.filter(|_| !self.input.composing.is_empty()) else {
            return;
        };
        let area = Rect::new(caret.x, caret.y, painter.ui_width(&self.input.composing) + 2.0, caret.h);
        painter.scene.set_layer(aide_ui::Layer::Floating);
        painter.fill(area, painter.theme.popup_bg);
        painter.fill(Rect::new(area.x, area.bottom() - 1.0, area.w, 1.0), painter.theme.text);
        painter.ui_text(area, area.x, &self.input.composing, painter.theme.text);
        painter.scene.node("composing", &self.input.composing, area);
    }

    /// Rebuilds the scene of the dialog window: the popup or the
    /// Preferences dialog, and the tooltip of what the mouse is on there.
    pub fn paint_dialog(&mut self) {
        self.swap_dialog();
        let measurer = self.measurer.clone();
        let mut scene = std::mem::take(&mut self.scene);
        scene.clear();
        let (hot, pressed) = (self.input.hot.clone(), self.input.pressed.clone());
        let (hot, pressed) = (hot.as_ref(), pressed.as_ref());
        let mut painter = Painter { scene: &mut scene, theme: &self.theme, metrics: self.metrics, measurer: measurer.as_ref(), hot, pressed };
        popup::paint(self, &mut painter);
        prefs::paint(self, &mut painter);
        form::paint(self, &mut painter);
        tooltip::paint(self, &mut painter);
        self.paint_composing(&mut painter);
        self.scene = scene;

        if self.refresh_hot() {
            self.request_redraw();
        }

        self.swap_dialog();
    }

    /// Gives every window its place. Also done before a program starts in
    /// one that was not painted yet, which so has its size from the start.
    pub(crate) fn lay_out(&mut self) {
        self.geometry.dock = self.dock.compute(Rect::new(0.0, 0.0, self.size.x, self.size.y));
        self.layout_editor();
        self.layout_panel();
    }

    /// Keeps the bottom panel scrolled to its end unless the user scrolled up.
    fn layout_panel(&mut self) {
        let side = aide_ui::DockSide::Bottom;
        let Some((panel, active)) = self.geometry.dock.panel(side).zip(self.dock.area(side).visible().map(str::to_string)) else {
            return;
        };

        if active == "debug" {
            return self.layout_debug(panel::body_of(panel));
        }

        if active == "git" {
            return self.layout_git(panel::body_of(panel));
        }

        match active.as_str() {
            "terminal" => self.layout_shell(panel::body_of(panel)),
            "run" => {
                let output = self.layout_tests(panel::body_of(panel));
                self.run.console.lay_out(output, (self.metrics.line, self.metrics.cell));
            }
            _ => {}
        }

        let visible = panel::visible_rows(panel::list_part(self, panel, &active), self.metrics.line);
        let end = self.panel_len(&active).saturating_sub(visible);
        let follows = matches!(active.as_str(), "run" | "terminal");
        let state = self.panels.entry(active).or_default();

        if state.scroll >= end {
            state.detached = false;
        }

        if state.scroll > end || (follows && !state.detached) {
            state.scroll = end;
        }
    }

    /// Recomputes the editor panes outside a paint, e.g. after the focus
    /// moved to the other pane and before a click is placed in it.
    pub(crate) fn layout_panes(&mut self) {
        self.layout_editor();
    }

    /// Computes the rectangles of the editor panes and tells their views
    /// how much fits.
    fn layout_editor(&mut self) {
        let mut area = self.geometry.dock.center;
        area.take_top(TAB_BAR_HEIGHT);
        self.geometry.trust_bar = self.os.trust.untrusted.is_some().then(|| area.take_top(crate::disk::BAR_HEIGHT));
        self.sync_agent_page();
        self.layout_agent(area);
        self.layout_compare(area);
        self.layout_profile(area);
        let asks = self.changed_on_disk().is_some() && !self.editors_covered();
        self.geometry.disk_bar = asks.then(|| area.take_top(crate::disk::BAR_HEIGHT));
        self.refresh_conflicts();
        self.layout_merge(area);
        let conflicts = self.conflict_state().is_some() && !self.editors_covered() && self.merge_shown().is_none();
        self.geometry.conflict_bar = conflicts.then(|| area.take_top(crate::disk::BAR_HEIGHT));
        self.geometry.crumbs = self.has_breadcrumbs().then(|| area.take_top(crate::outline::BAR_HEIGHT));
        self.editors.clamp_views();
        let split = self.editors.split;
        let (focused, other) = split_areas(area, split);
        let (focused, rendered) = self.split_markdown(focused);
        self.geometry.markdown = rendered;
        self.geometry.editor_area = focused;
        self.geometry.editor_text = {
            let strip = self.minimap_strip(focused);
            self.geometry.minimap = strip;
            self.layout_pane(self.editors.active, focused, strip.map_or(0.0, |strip| strip.w))
        };
        self.geometry.other = split.zip(other).map(|(split, area)| crate::ide::OtherPane { area, text: self.layout_pane(Some(split.other), area, 0.0) });
        self.sync_outlines();
        self.layout_markdown();
        self.update_minimap();
        self.refresh_marks();
        let (row, other) = (self.metrics.row, self.geometry.other.map(|pane| pane.area));
        let room = |tab: Option<usize>, area: Option<Rect>| tab.zip(area.map(|area| pictures::split(area, row).1));
        self.sync_pictures([room(self.editors.active, Some(focused)), room(split.map(|split| split.other), other)]);
    }

    /// Sizes the view of one pane and returns its text rectangle; at its
    /// right `reserved` is kept for the minimap.
    fn layout_pane(&mut self, tab: Option<usize>, mut area: Rect, reserved: f32) -> Rect {
        let metrics = self.metrics;
        let Some((document, view)) = tab.and_then(|index| self.editors.pair_mut(index)) else {
            return area;
        };
        let gutter = editor::gutter_width(document.rope().len_lines(), &metrics);
        area.take_left(gutter);
        area.take_right(editor::SCROLLBAR_WIDTH + reserved);
        view.visible_lines = ((area.h / metrics.line).floor() as usize).max(1);
        view.visible_columns = ((area.w / metrics.cell).floor() as usize).max(1);
        let wraps = view.wrap_choice.unwrap_or(document.settings.word_wrap);
        // A cell is left for white space at the end of a row.
        let wrap = Wrap { width: view.visible_columns.saturating_sub(1), tab_width: document.settings.indent_width.max(1) };
        view.set_wrap(wraps.then_some(wrap), document.rope());
        view.clamp_scroll(document.rope());
        area
    }
}

/// Rectangles of the focused pane and, when the editor is split, the other.
fn split_areas(area: Rect, split: Option<crate::tabs::Split>) -> (Rect, Option<Rect>) {
    let Some(split) = split else {
        return (area, None);
    };
    let half = (area.w / 2.0).floor();
    let left = Rect::new(area.x, area.y, half, area.h);
    let right = Rect::new(area.x + half + 1.0, area.y, area.w - half - 1.0, area.h);

    if split.active_on_right {
        (right, Some(left))
    } else {
        (left, Some(right))
    }
}
