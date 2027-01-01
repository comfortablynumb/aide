use super::icons::Icon;
use super::painter::Painter;
use super::text_field::{self, FieldLook};
use crate::calls::{Branch, INDENT};
use crate::fields::FieldId;
use crate::ide::{Focus, Ide};
use crate::panels::{PanelLine, Tone};
use crate::target::Target;
use crate::term_session::TermPlace;
use aide_term::Color as TermColor;
use aide_ui::{Color, DockSide, Point, Rect, TextSpan};

const HEADER: f32 = 30.0;
const PADDING: f32 = 12.0;
/// Characters of a line that are drawn.
const LONGEST: usize = 400;

/// Height of one row and how many fit in the bottom panel's body.
pub(crate) fn visible_rows(panel: Rect, line_height: f32) -> usize {
    (((panel.h - HEADER - 1.0) / line_height).floor() as usize).max(1)
}

/// The panel without the row of tabs of the terminal, and without the
/// tests listed beside the output of a run.
pub(crate) fn list_part(ide: &Ide, panel: Rect, window: &str) -> Rect {
    let tabs = if window == "terminal" { crate::shell_tabs::TABS } else { 0.0 };
    let tests = if window == "run" && ide.shows_tests() { ide.run.tests.view.rects.output.x - panel.x } else { 0.0 };
    Rect::new(panel.x + tests, panel.y + tabs, panel.w - tests, panel.h - tabs)
}

/// What is left of the bottom panel below its row of tabs.
pub(crate) fn body_of(mut panel: Rect) -> Rect {
    panel.take_top(1.0 + HEADER);
    panel
}

/// Paints the windows that are more than a list of lines. Tells whether
/// `active` is one of them now.
fn paint_special(ide: &Ide, painter: &mut Painter, (panel, active): (Rect, &str)) -> bool {
    match active {
        "debug" => super::debug::paint(ide, painter),
        "git" => super::git::paint(ide, painter),
        "terminal" => return super::shell_tabs::paint(ide, painter, panel),
        "run" => {
            let Some(session) = ide.run.console.full_screen() else {
                return false;
            };
            painter.scene.hit(panel, Target::TermArea(TermPlace::Run));
            super::term::paint(ide, painter, (session, TermPlace::Run));
        }
        _ => return false,
    }

    true
}

/// Paints the visible bottom tool window: a tab per window, then its rows.
pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some(mut panel) = ide.geometry.dock.panel(DockSide::Bottom) else {
        return;
    };
    let Some(active) = ide.dock.area(DockSide::Bottom).visible() else {
        return;
    };
    let line_height = painter.metrics.line;
    let visible = visible_rows(list_part(ide, panel, active), line_height);
    panel.take_top(1.0);
    paint_header(ide, painter, panel.take_top(HEADER), active);
    painter.scene.hit(panel, Target::PanelArea(active.to_string()));
    painter.scene.node("tool-window", active, panel);

    if paint_special(ide, painter, (panel, active)) {
        return;
    }

    if active == "run" && ide.shows_tests() {
        super::test_list::paint(ide, painter);
    }

    let panel = list_part(ide, panel, active);
    let state = ide.panels.get(active).copied().unwrap_or_default();
    let focused = ide.focus == Focus::Panel(active.to_string());
    let lines = shown_lines(ide, active, (state.scroll, visible));

    paint_rows(ide, painter, (panel, active, &lines));

    if active == "terminal" {
        paint_command(ide, painter, (panel, visible, focused));
    }

    if lines.is_empty() {
        let row = Rect::new(panel.x, panel.y + 6.0, panel.w, painter.metrics.row);
        painter.ui_text(row, row.x + PADDING, empty_text(active), painter.theme.text_dim);
    }
}

/// The rows of a tool window that are in view.
fn paint_rows(ide: &Ide, painter: &mut Painter, (panel, active, lines): (Rect, &str, &[PanelLine])) {
    let state = ide.panels.get(active).copied().unwrap_or_default();
    let focused = ide.focus == Focus::Panel(active.to_string()) && !(active == "run" && ide.in_tests());
    let line_height = painter.metrics.line;

    for (slot, line) in lines.iter().enumerate() {
        let row = Rect::new(panel.x, panel.y + slot as f32 * line_height, panel.w, line_height).intersect(&panel);
        let index = state.scroll + slot;

        if state.selection().is_some_and(|rows| rows.contains(&index)) {
            painter.fill(row, if focused { painter.theme.selection } else { painter.theme.hover });
        }

        paint_content(ide, painter, row, (active, index, line));
        let target = Target::PanelRow { window: active.to_string(), index };
        painter.highlight(row, &target);
        painter.scene.hit(row, target);

        if active == "usages" {
            paint_call_arrow(ide, painter, (row, index));
            super::preview::paint_check(ide, painter, (row, index));
        }
    }

    if active == "run" {
        paint_cursor(painter, ide.run.console.cursor, (panel, state.scroll, focused));
    }
}

/// What a row says: what a rename does, or a line of output.
fn paint_content(ide: &Ide, painter: &mut Painter, row: Rect, (active, index, line): (&str, usize, &PanelLine)) {
    let previewed = super::preview::shown_in(ide, active).and_then(|preview| Some((preview, preview.rows().nth(index)?)));
    let colors = ide.run.console.colors_of(index);

    match previewed {
        Some((preview, at)) => super::preview::paint_row(painter, row, (preview, at, line)),
        None if active == "run" && !colors.is_empty() && line.location.is_none() => paint_colored(painter, row, (&line.text, colors)),
        None => paint_line(painter, row, line),
    }
}

/// A line in the colours the program gave it.
pub(super) fn paint_colored(painter: &mut Painter, row: Rect, (text, colors): (&str, &[(usize, TermColor)])) {
    let end = text.char_indices().nth(LONGEST).map_or(text.len(), |(end, _)| end);
    let starts = std::iter::once((0, TermColor::Default)).chain(colors.iter().copied());
    let ends = colors.iter().map(|(start, _)| *start).chain([text.len()]);
    let spans = starts.zip(ends).filter_map(|((start, color), next)| {
        let text = text.get(start..next.min(end)).filter(|text| !text.is_empty())?;
        Some(TextSpan { text: text.replace('\t', "    "), color: super::term::named(painter.theme, color).unwrap_or(painter.theme.text) })
    });
    let spans = spans.collect();
    painter.code_line(Point::new(row.x + PADDING, row.y), row, spans);
}

/// Where a program that runs in a terminal writes next, and what is typed
/// goes: a block while the window has the keyboard, else a frame.
pub(super) fn paint_cursor(painter: &mut Painter, cursor: Option<(usize, usize)>, (panel, scroll, focused): (Rect, usize, bool)) {
    let Some((slot, column)) = cursor.and_then(|(row, column)| Some((row.checked_sub(scroll)?, column))) else {
        return;
    };
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);
    let place = Rect::new(panel.x + PADDING + column as f32 * cell, panel.y + slot as f32 * line, cell, line);

    if place.bottom() > panel.bottom() + 1.0 || place.right() > panel.right() {
        return;
    }

    match focused {
        true => painter.fill(place, painter.theme.caret),
        false => super::term::paint_idle_cursor(painter, place),
    }

    painter.scene.node("program-cursor", if focused { "typing" } else { "" }, place);
}

/// The arrow of a function that has calls below it, in the call hierarchy.
fn paint_call_arrow(ide: &Ide, painter: &mut Painter, (line, index): (Rect, usize)) {
    let Some(row) = ide.lsp.calls.as_ref().and_then(|tree| tree.rows.get(index)).filter(|row| row.branch != Branch::Empty) else {
        return;
    };
    let width = INDENT as f32 * painter.metrics.cell;
    let arrow = Rect::new(line.x + PADDING + row.depth as f32 * width, line.y, width, line.h).intersect(&line);
    painter.icon(arrow, if row.branch == Branch::Open { Icon::ChevronDown } else { Icon::ChevronRight }, painter.theme.text_dim);
    painter.widget(arrow, Target::CallArrow(index), "arrow", &row.item.name);
}

fn shown_lines(ide: &Ide, active: &str, (scroll, visible): (usize, usize)) -> Vec<PanelLine> {
    let mut lines = ide.panel_lines(active, scroll, visible);

    if active == "terminal" && !ide.terminal.input.is_empty() && scroll + lines.len() > ide.terminal.lines.len() {
        // What is typed is painted as a field, over this row.
        lines.last_mut().into_iter().for_each(|line| line.text.truncate("\u{276F} ".len()));
    }

    lines
}

/// The command line of the terminal, over its last row.
fn paint_command(ide: &Ide, painter: &mut Painter, (panel, visible, focused): (Rect, usize, bool)) {
    let first = ide.panels.get("terminal").map_or(0, |state| state.scroll);
    let Some(slot) = ide.terminal.lines.len().checked_sub(first).filter(|slot| *slot < visible) else {
        return;
    };
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);
    let left = panel.x + PADDING + 2.0 * cell;
    let area = Rect::new(left, panel.y + slot as f32 * line, panel.right() - left, line).intersect(&panel);
    text_field::paint_message(painter, area, &ide.terminal.input, FieldLook { id: FieldId::Command, focused, hint: "" });
}

fn empty_text(window: &str) -> &'static str {
    match window {
        "run" => "Nothing has run yet. Press Shift+F10 to run, Ctrl+F9 to build.",
        "problems" => "No problems found.",
        "usages" => "Find Usages and Call Hierarchy list what they find here.",
        _ => "",
    }
}

fn paint_header(ide: &Ide, painter: &mut Painter, header: Rect, active: &str) {
    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
    let mut x = header.x + PADDING;

    for id in &ide.dock.area(DockSide::Bottom).windows {
        let mut title = Ide::panel_title(id);
        let count = if id == "problems" { ide.problem_count() } else { 0 };

        if count > 0 {
            title = format!("{title} ({count})");
        }

        let width = painter.ui_width(&title);
        let tab = Rect::new(x - 6.0, header.y, width + 12.0, header.h - 1.0);
        let color = if id == active { painter.theme.text } else { painter.theme.text_dim };
        painter.ui_text(header, x, &title, color);

        if id == active {
            painter.fill(Rect::new(x, header.bottom() - 3.0, width, 2.0), painter.theme.accent);
        }

        painter.widget(tab, Target::PanelTab(id.clone()), "panel-tab", &title);
        x += width + 24.0;
    }

    if active == "run" && ide.run.running.is_none() {
        paint_run_buttons(ide, painter, (header, x));
    }

    if let Some(preview) = super::preview::shown_in(ide, active) {
        super::preview::paint_buttons(painter, (header, x), preview);
    }

    let maximized = ide.dock.area(DockSide::Bottom).maximized;
    let grow = Rect::new(header.right() - 64.0, header.y, 28.0, header.h);
    painter.icon(grow, if maximized { Icon::ChevronDown } else { Icon::ChevronUp }, painter.theme.text_dim);
    let label = if maximized { "Restore the height of the tool window" } else { "Maximize the tool window" };
    painter.widget(grow, Target::Command("window.maximize_bottom".into()), "button", label);
    let hide = Rect::new(header.right() - 34.0, header.y, 28.0, header.h);
    painter.ui_text_centered(hide, "\u{2014}", painter.theme.text_dim);
    painter.widget(hide, Target::Stripe(active.to_string()), "button", "Hide tool window");
}

/// What can be done about a run that failed, behind the tabs: run its
/// failed tests again, ask the agent.
fn paint_run_buttons(ide: &Ide, painter: &mut Painter, (header, mut x): (Rect, f32)) {
    let count = ide.run.failed_tests();

    if count > 0 {
        let label = format!("Run {}", crate::util::count_of(count, "Failed Test", "s"));
        x += paint_header_button(painter, (header, x), (&label, "run.failed_tests", painter.theme.error));
    }

    if ide.run.has_failed() {
        paint_header_button(painter, (header, x), ("Ask Agent Why It Failed", "agent.ask_about_run", painter.theme.accent));
    }
}

/// A button of the header; returns the room it takes.
pub(super) fn paint_header_button(painter: &mut Painter, (header, x): (Rect, f32), (label, command, color): (&str, &str, Color)) -> f32 {
    let area = Rect::new(x + 6.0, header.y + 3.0, painter.ui_width(label) + 20.0, header.h - 7.0);
    painter.fill(area, painter.theme.hover);
    painter.ui_text_centered(area, label, color);
    painter.widget(area, Target::Command(command.into()), "button", label);
    area.w + 8.0
}

pub(super) fn tone_color(painter: &Painter, tone: Tone) -> Color {
    match tone {
        Tone::Normal => painter.theme.text,
        Tone::Dim => painter.theme.text_dim,
        Tone::Error => painter.theme.error,
        Tone::Warning => painter.theme.warning,
        Tone::Link => painter.theme.accent,
        Tone::Good => painter.theme.success,
    }
}

pub(super) fn paint_line(painter: &mut Painter, row: Rect, line: &PanelLine) {
    let color = tone_color(painter, line.tone);
    let text = crate::util::truncate(&line.text, LONGEST).replace('\t', "    ");
    painter.code_line(Point::new(row.x + PADDING, row.y), row, vec![TextSpan { text, color }]);
}
