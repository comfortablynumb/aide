use super::icons::Icon;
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
    let left = bar.x + paint_agent_tab(ide, painter, bar);
    let compared = ide.editors.compare.compared.as_ref().map(|compared| PageTab {
        title: compared.title(),
        shown: ide.editors.compare.shown,
        target: Target::CompareTab,
        close: ("compare.close", "Close the comparison"),
    });
    let profiled = ide.profile.page.profiled.as_ref().map(|profiled| PageTab {
        title: format!("Profile: {}", profiled.name),
        shown: ide.profile.page.shown,
        target: Target::ProfileTab,
        close: ("profile.close", "Close the profile"),
    });
    let left =
        [compared, profiled].iter().flatten().fold(left, |left, tab| left + paint_page_tab(painter, Rect::new(left, bar.y, bar.right() - left, bar.h), tab));
    let titles: Vec<String> = (0..ide.editors.tabs.len()).map(|index| tab_title(ide, index)).collect();
    let widths: Vec<f32> = titles.iter().map(|title| painter.ui_width(title) + PADDING * 2.0 + CLOSE_SIZE + 6.0).collect();
    let room = bar.right() - left;

    let first = first_shown(&widths, (ide.editors.active, room));
    let mut x = left;

    for index in first..titles.len() {
        if x >= bar.right() {
            break;
        }

        let tab = Rect::new(x, bar.y, widths[index], bar.h - 1.0).intersect(&bar);
        paint_tab(ide, painter, tab, TabInfo { index, title: &titles[index] });
        x += widths[index];
    }
}

/// The first tab shown when they do not all fit in `room`: as few as
/// needed are left out on the left for the active one to be in view.
fn first_shown(widths: &[f32], (active, room): (Option<usize>, f32)) -> usize {
    let Some(active) = active.filter(|active| *active < widths.len()) else {
        return 0;
    };
    let mut used = 0.0;
    let fitting = (0..=active).rev().take_while(|index| {
        used += widths[*index];
        used <= room
    });
    active + 1 - fitting.count().max(1)
}

/// The first tab, always there: the conversation with the coding agent.
/// Returns its width.
fn paint_agent_tab(ide: &Ide, painter: &mut Painter, bar: Rect) -> f32 {
    let (page, theme) = (&ide.agent.page, painter.theme);
    let (waits, busy) = ide.agents().fold((false, false), |(waits, busy), agent| (waits || agent.page.wants_attention, busy || agent.is_busy()));
    let state = match (waits, busy) {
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

    let color = match (waits, page.shown) {
        (true, _) => theme.warning,
        (false, true) => theme.text,
        (false, false) => theme.accent,
    };
    painter.ui_text(tab, tab.x + PADDING, &title, color);
    painter.widget(tab, Target::AgentTab, "tab", "Agent");
    painter.fill(Rect::new(tab.right(), tab.y + 6.0, 1.0, tab.h - 12.0), theme.separator);
    width + 1.0
}

/// The tab of a page that is no file: Compare, Profile.
struct PageTab {
    title: String,
    shown: bool,
    target: Target,
    /// The command that closes it, and what the button is called.
    close: (&'static str, &'static str),
}

/// Paints the tab of a page; returns its width.
fn paint_page_tab(painter: &mut Painter, bar: Rect, page: &PageTab) -> f32 {
    let width = painter.ui_width(&page.title) + PADDING * 2.0 + CLOSE_SIZE + 6.0;
    let tab = Rect::new(bar.x, bar.y, width, bar.h - 1.0).intersect(&bar);

    if page.shown {
        painter.fill(tab, painter.theme.editor_bg);
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 3.0), painter.theme.accent);
    }

    let color = if page.shown { painter.theme.text } else { painter.theme.text_dim };
    painter.ui_text(tab, tab.x + PADDING, &page.title, color);
    painter.widget(tab, page.target.clone(), "tab", &page.title);
    let corner = corner_of(tab);
    painter.ui_text_centered(corner, "\u{00D7}", painter.theme.text_dim);
    painter.widget(corner, Target::Command(page.close.0.into()), "button", page.close.1);
    width
}

/// Where the close button or the pin of a tab is.
fn corner_of(tab: Rect) -> Rect {
    Rect::new(tab.right() - PADDING - CLOSE_SIZE + 4.0, tab.y + (tab.h - CLOSE_SIZE) / 2.0, CLOSE_SIZE, CLOSE_SIZE)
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
    let active = ide.editors.active == Some(info.index) && !ide.editors_covered();

    if active {
        painter.fill(tab, painter.theme.editor_bg);
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 3.0), painter.theme.accent);
    }

    if ide.editors.split.is_some_and(|split| split.other == info.index) {
        painter.fill(Rect::new(tab.x, tab.bottom() - 2.0, tab.w, 3.0), painter.theme.text_dim);
    }

    // A preview is a shade weaker than the tabs that stay.
    let color = match (active, ide.editors.tabs[info.index].preview) {
        (true, false) => painter.theme.text,
        (false, true) => painter.theme.gutter_text,
        _ => painter.theme.text_dim,
    };
    painter.ui_text(tab, tab.x + PADDING, info.title, color);
    painter.widget(tab, Target::Tab(info.index), "tab", info.title);
    let corner = corner_of(tab);

    if ide.editors.tabs[info.index].pinned {
        painter.icon(corner, Icon::Pin, painter.theme.text_dim);
        return painter.widget(corner, Target::TabPin(info.index), "button", "Unpin tab");
    }

    painter.ui_text_centered(corner, "\u{00D7}", painter.theme.text_dim);
    painter.widget(corner, Target::TabClose(info.index), "button", "Close tab");
}

#[cfg(test)]
mod tests {
    use super::first_shown;

    #[test]
    fn the_active_tab_is_always_in_view() {
        let widths = [100.0, 100.0, 100.0, 100.0];
        assert_eq!(first_shown(&widths, (Some(1), 250.0)), 0);
        assert_eq!(first_shown(&widths, (Some(3), 250.0)), 2);
        assert_eq!(first_shown(&widths, (Some(2), 50.0)), 2, "even when it does not fit itself");
        assert_eq!(first_shown(&widths, (None, 50.0)), 0);
        assert_eq!(first_shown(&[], (Some(0), 50.0)), 0);
    }
}
