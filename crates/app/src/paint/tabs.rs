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
    let mut x = bar.x;

    for index in 0..ide.editors.tabs.len() {
        let title = tab_title(ide, index);
        let width = painter.ui_width(&title) + PADDING * 2.0 + CLOSE_SIZE + 6.0;
        let tab = Rect::new(x, bar.y, width, bar.h - 1.0).intersect(&bar);
        paint_tab(ide, painter, tab, TabInfo { index, title: &title });
        x += width;
    }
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
    let active = ide.editors.active == Some(info.index);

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
