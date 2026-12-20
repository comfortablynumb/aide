use super::painter::Painter;
use super::TAB_BAR_HEIGHT;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::Rect;

const CLOSE_SIZE: f32 = 16.0;
const PADDING: f32 = 12.0;

/// Paints the editor tab bar across the top of the centre area.
pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let mut center = ide.geometry.dock.center;
    let bar = center.take_top(TAB_BAR_HEIGHT);
    painter.fill(bar, painter.theme.panel_bg);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), painter.theme.border);
    let mut x = bar.x + paint_agent_tab(ide, painter, bar);

    for index in 0..ide.editors.tabs.len() {
        let title = tab_title(ide, index);
        let width = painter.ui_width(&title) + PADDING * 2.0 + CLOSE_SIZE + 6.0;
        let tab = Rect::new(x, bar.y, width, bar.h - 1.0).intersect(&bar);
        paint_tab(ide, painter, tab, TabInfo { index, title: &title });
        x += width;
    }
}

/// The first tab, always there: the conversation with the coding agent.
/// Returns its width.
fn paint_agent_tab(ide: &Ide, painter: &mut Painter, bar: Rect) -> f32 {
    let (page, theme) = (&ide.agent.page, painter.theme);
    let state = match (page.wants_attention, ide.agent.is_busy()) {
        (true, _) => " \u{25CF}",
        (false, true) => " \u{2026}",
        (false, false) => "",
    };
    let title = format!("\u{2726} Agent{state}");
    let width = painter.ui_width(&title) + PADDING * 2.0;
    let tab = Rect::new(bar.x, bar.y, width, bar.h - 1.0).intersect(&bar);

    if page.shown {
        painter.fill(tab, theme.editor_bg);
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 3.0), theme.accent);
    }

    let color = match (page.wants_attention, page.shown) {
        (true, _) => theme.warning,
        (false, true) => theme.text,
        (false, false) => theme.accent,
    };
    painter.ui_text(tab, tab.x + PADDING, &title, color);
    painter.widget(tab, Target::AgentTab, "tab", "Agent");
    painter.fill(Rect::new(tab.right(), tab.y + 6.0, 1.0, tab.h - 12.0), theme.separator);
    width + 1.0
}

struct TabInfo<'a> {
    index: usize,
    title: &'a str,
}

fn tab_title(ide: &Ide, index: usize) -> String {
    let dirty = ide.editors.document(index).is_some_and(|doc| doc.buffer().is_dirty());
    let title = ide.editors.title(index);

    if dirty {
        return format!("{title} \u{2022}");
    }

    title
}

fn paint_tab(ide: &Ide, painter: &mut Painter, tab: Rect, info: TabInfo) {
    let active = ide.editors.active == Some(info.index) && !ide.agent.page.shown;

    if active {
        painter.fill(tab, painter.theme.editor_bg);
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 3.0), painter.theme.accent);
    }

    if ide.editors.split.is_some_and(|split| split.other == info.index) {
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 3.0), painter.theme.text_dim);
    }

    let color = if active { painter.theme.text } else { painter.theme.text_dim };
    painter.ui_text(tab, tab.x + PADDING, info.title, color);
    painter.widget(tab, Target::Tab(info.index), "tab", info.title);
    let close = Rect::new(tab.right() - PADDING - CLOSE_SIZE + 4.0, tab.y + (tab.h - CLOSE_SIZE) / 2.0, CLOSE_SIZE, CLOSE_SIZE);
    painter.ui_text_centered(close, "\u{00D7}", painter.theme.text_dim);
    painter.widget(close, Target::TabClose(info.index), "button", "Close tab");
}
