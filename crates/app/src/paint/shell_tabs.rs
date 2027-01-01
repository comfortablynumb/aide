//! Paints the tabs of the Terminal tool window and the shell in view.

use super::painter::Painter;
use crate::ide::Ide;
use crate::shell_tabs::TABS;
use crate::target::Target;
use crate::term_session::TermPlace;
use aide_ui::Rect;

const PADDING: f32 = 12.0;
const CLOSE: f32 = 16.0;

struct TabLook<'a> {
    title: &'a str,
    /// `None` is the Commands tab, which has no close button.
    index: Option<usize>,
    active: bool,
}

/// Paints a tab at `x` and returns where the next one starts.
fn paint_tab(painter: &mut Painter, row: Rect, x: f32, look: TabLook) -> f32 {
    let close = if look.index.is_some() { CLOSE + 4.0 } else { 0.0 };
    let width = painter.ui_width(look.title);
    let tab = Rect::new(x - 6.0, row.y, width + 12.0 + close, row.h - 1.0).intersect(&row);

    if look.active {
        painter.fill(tab, painter.theme.hover);
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 2.0), painter.theme.accent);
    }

    painter.ui_text(tab, x, look.title, if look.active { painter.theme.text } else { painter.theme.text_dim });
    painter.widget(tab, Target::TermTab(look.index), "terminal-tab", look.title);

    if let Some(index) = look.index {
        let corner = Rect::new(x + width + 4.0, row.y + (row.h - CLOSE) / 2.0, CLOSE, CLOSE).intersect(&row);
        painter.ui_text_centered(corner, "\u{00D7}", painter.theme.text_dim);
        painter.widget(corner, Target::TermTabClose(index), "button", "Close terminal");
    }

    x + width + close + 14.0
}

fn paint_tabs(ide: &Ide, painter: &mut Painter, row: Rect) {
    let tabs = &ide.terminal.tabs;
    let mut x = row.x + PADDING;

    if tabs.sessions.is_empty() || !ide.terminal.lines.is_empty() {
        x = paint_tab(painter, row, x, TabLook { title: "Commands", index: None, active: tabs.current.is_none() });
    }

    for (index, title) in tabs.titles().iter().enumerate() {
        x = paint_tab(painter, row, x, TabLook { title, index: Some(index), active: tabs.current == Some(index) });
    }

    let add = Rect::new(x - 4.0, row.y + 2.0, 24.0, row.h - 5.0).intersect(&row);
    painter.ui_text_centered(add, "+", painter.theme.text);
    painter.widget(add, Target::Command("terminal.new_tab".into()), "button", "New terminal");
    painter.fill(Rect::new(row.x, row.bottom() - 1.0, row.w, 1.0), painter.theme.border);
}

/// Paints the row of tabs, and the shell unless the Commands tab is in
/// view; true when it did.
pub(crate) fn paint(ide: &Ide, painter: &mut Painter, body: Rect) -> bool {
    paint_tabs(ide, painter, Rect::new(body.x, body.y, body.w, TABS));
    let Some(session) = ide.terminal.tabs.active() else {
        return false;
    };
    painter.scene.hit(Rect::new(body.x, body.y + TABS, body.w, (body.h - TABS).max(0.0)), Target::TermArea(TermPlace::Shell));
    super::term::paint(ide, painter, (session, TermPlace::Shell));

    if !session.is_running() {
        let area = ide.terminal.tabs.area;
        let row = Rect::new(area.x, area.bottom() - painter.metrics.row, area.w, painter.metrics.row);
        painter.fill(row, painter.theme.popup_bg);
        painter.ui_text(row, row.x + PADDING, &format!("{} {}", session.name, session.status()), painter.theme.text_dim);
    }

    true
}
