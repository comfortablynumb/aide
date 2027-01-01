//! Paints the Debug tool window: toolbar, frames, tree and console.

use super::debug_low;
use super::painter::Painter;
use super::text_field::{self, FieldLook};
use crate::debug::{DebugPane, DebugView, Exceptions, TreeKind, TreeLine};
use crate::fields::FieldId;
use crate::ide::{Focus, Ide};
use crate::target::Target;
use crate::term_session::TermPlace;
use aide_ui::{Color, Rect};

const PADDING: f32 = 10.0;
const INDENT: f32 = 16.0;
const BUTTON: f32 = 26.0;

/// A toolbar button: glyph, command, tooltip, colour when it applies.
struct Button {
    glyph: &'static str,
    command: &'static str,
    label: &'static str,
    color: Color,
    enabled: bool,
    /// Starts a new group: a line is drawn before it.
    separated: bool,
}

fn buttons(ide: &Ide, painter: &Painter) -> Vec<Button> {
    let debug = &ide.debug;
    let (active, stopped) = (debug.is_active(), debug.stop.is_some());
    let theme = painter.theme;
    let button = |glyph, command, label, color, enabled, separated| Button { glyph, command, label, color, enabled, separated };
    vec![
        button("\u{21BB}", "debug.rerun", "Rerun", theme.success, debug.last.is_some(), true),
        button("\u{2295}", "debug.attach", "Attach to a Running Process", theme.text, !active, false),
        button("\u{25A0}", "debug.stop", "Stop", theme.error, active, false),
        button("\u{25B6}", "debug.continue", "Resume Program", theme.success, stopped, true),
        button("\u{2016}", "debug.pause", "Pause Program", theme.text, active && !stopped, false),
        button("\u{21B7}", "debug.step_over", "Step Over", theme.accent, stopped, true),
        button("\u{2193}", "debug.step_into", "Step Into", theme.accent, stopped, false),
        button("\u{2191}", "debug.step_out", "Step Out", theme.accent, stopped, false),
        button("\u{21E5}", "debug.run_to_cursor", "Run to Cursor", theme.accent, stopped, false),
        button("?", "agent.ask_about_stop", "Why Did It Stop Here? (Ask Agent)", theme.accent, stopped, false),
        button("\u{2630}", "debug.view_breakpoints", "View Breakpoints", theme.text, true, true),
        button("\u{2298}", "debug.mute_breakpoints", "Mute Breakpoints", theme.error, true, false),
        button("!", "debug.exceptions", exceptions_label(ide.exceptions()), theme.warning, ide.exceptions() != Exceptions::Off, false),
        button("\u{2715}", "debug.clear_breakpoints", "Remove All Breakpoints", theme.text_dim, !debug.breakpoints.is_empty(), false),
    ]
}

fn exceptions_label(choice: Exceptions) -> &'static str {
    match choice {
        Exceptions::Uncaught => "Stops at panics and exceptions nothing catches; click to change",
        Exceptions::All => "Stops at every panic and exception; click to change",
        Exceptions::Off => "Does not stop at panics and exceptions; click to change",
    }
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let rects = ide.debug.ui.rects;
    let x = paint_views(ide, painter, rects.toolbar);
    paint_buttons(ide, painter, rects.toolbar, x);
    painter.fill(Rect::new(rects.toolbar.x, rects.toolbar.bottom() - 1.0, rects.toolbar.w, 1.0), painter.theme.border);

    match ide.debug.ui.view {
        DebugView::Console => paint_console(ide, painter, rects.console),
        DebugView::Memory => {
            let mut area = rects.console;
            let input = area.take_top(rects.input.h);
            paint_input(ide, painter, input);
            debug_low::paint_memory(ide, painter, area);
        }
        DebugView::Code => {
            debug_low::paint_code(ide, painter, rects.code);
            debug_low::paint_registers(ide, painter, rects.registers);
        }
        DebugView::Variables => {
            paint_frames(ide, painter);
            paint_input(ide, painter, rects.input);
            paint_tree(ide, painter, rects.tree);
            painter.fill(Rect::new(rects.frames.right() - 1.0, rects.thread.y, 1.0, rects.console.h), painter.theme.border);
            painter.scene.hit(rects.splitter, Target::DebugSplitter);
        }
    }
}

const VIEWS: [(DebugView, &str); 4] =
    [(DebugView::Variables, "Threads & Variables"), (DebugView::Console, "Console"), (DebugView::Memory, "Memory"), (DebugView::Code, "Disassembly")];

/// The view tabs; returns where the buttons start.
fn paint_views(ide: &Ide, painter: &mut Painter, toolbar: Rect) -> f32 {
    let mut x = toolbar.x + PADDING;

    for (view, title) in VIEWS {
        let width = painter.ui_width(title);
        let active = ide.debug.ui.view == view;
        painter.ui_text(toolbar, x, title, if active { painter.theme.text } else { painter.theme.text_dim });

        if active {
            painter.fill(Rect::new(x, toolbar.bottom() - 3.0, width, 2.0), painter.theme.accent);
        }

        painter.widget(Rect::new(x - 6.0, toolbar.y, width + 12.0, toolbar.h - 1.0), Target::DebugView(view), "debug-view", title);
        x += width + 20.0;
    }

    x
}

fn paint_buttons(ide: &Ide, painter: &mut Painter, toolbar: Rect, mut x: f32) {
    for button in buttons(ide, painter) {
        if button.separated {
            painter.fill(Rect::new(x + 3.0, toolbar.y + 7.0, 1.0, toolbar.h - 14.0), painter.theme.separator);
            x += 9.0;
        }

        let area = Rect::new(x, toolbar.y + 2.0, BUTTON, toolbar.h - 5.0);

        let chosen = match button.command {
            "debug.mute_breakpoints" => ide.debug.muted,
            "debug.exceptions" => ide.exceptions() == Exceptions::All,
            _ => false,
        };

        if chosen {
            painter.fill(area, painter.theme.selection);
        }

        painter.ui_text_centered(area, button.glyph, if button.enabled { button.color } else { painter.theme.gutter_text });
        painter.widget(area, Target::Command(button.command.into()), "button", button.label);
        x += BUTTON + 2.0;
    }

    let status = ide.debug_status();
    let width = painter.ui_width(&status);
    let at = (toolbar.right() - width - PADDING).max(x + PADDING);
    let clip = Rect::new(at, toolbar.y, (toolbar.right() - at).max(0.0), toolbar.h);
    painter.ui_text(clip, at, &status, if ide.debug.stop.is_some() { painter.theme.warning } else { painter.theme.text_dim });
    painter.scene.node("debug-status", &status, clip);
}

/// Whether the list `pane` has the keyboard.
fn has_keys(ide: &Ide, pane: DebugPane) -> bool {
    ide.focus == Focus::Panel("debug".into()) && ide.debug.ui.pane == pane && !ide.debug.ui.typing
}

fn paint_frames(ide: &Ide, painter: &mut Painter) {
    let rects = ide.debug.ui.rects;
    let debug = &ide.debug;
    painter.scene.hit(rects.frames, Target::DebugPane(DebugPane::Frames));
    painter.scene.node("debug-frames", "Frames", rects.frames);

    match ide.debug_thread_name() {
        Some(name) => {
            let label = format!("{name} \u{25BE}");
            painter.ui_text(rects.thread, rects.thread.x + PADDING, &label, painter.theme.text);
            painter.widget(rects.thread, Target::DebugThread, "debug-thread", &name);
        }
        None => painter.ui_text(rects.thread, rects.thread.x + PADDING, "Frames", painter.theme.text_dim),
    }

    painter.fill(Rect::new(rects.thread.x, rects.thread.bottom() - 1.0, rects.thread.w, 1.0), painter.theme.border);
    let row = painter.metrics.row;

    if debug.frames.is_empty() {
        let text = if debug.is_active() { "Frames are not available while the program runs" } else { "Frames appear here when the program pauses" };
        let first = Rect::new(rects.frames.x, rects.frames.y + 2.0, rects.frames.w - 2.0, row);
        return painter.ui_text(first, first.x + PADDING, text, painter.theme.text_dim);
    }

    for (slot, (index, frame)) in debug.frames.iter().enumerate().skip(debug.ui.frames_scroll).enumerate() {
        let area = Rect::new(rects.frames.x, rects.frames.y + slot as f32 * row, rects.frames.w - 1.0, row);

        if area.bottom() > rects.frames.bottom() {
            break;
        }

        if index == debug.frame {
            painter.fill(area, if has_keys(ide, DebugPane::Frames) { painter.theme.selection } else { painter.theme.hover });
        }

        let (name, place) = (crate::debug::short_frame_name(&frame.name), crate::debug::frame_place(frame));
        let color = if frame.path.is_some() { painter.theme.text } else { painter.theme.text_dim };
        painter.ui_text(area, area.x + PADDING, name, color);
        let after = area.x + PADDING + painter.ui_width(name) + 10.0;
        painter.ui_text(area, after, &place, painter.theme.text_dim);
        painter.widget(area, Target::DebugFrame(index), "debug-frame", &format!("{} {place}", frame.name));
    }
}

fn paint_input(ide: &Ide, painter: &mut Painter, input: Rect) {
    let ui = &ide.debug.ui;
    let field = Rect::new(input.x + 6.0, input.y + 3.0, input.w - 12.0, input.h - 6.0);
    painter.fill(field, painter.theme.editor_bg);
    let typing = ui.typing && ide.focus == Focus::Panel("debug".into());
    painter.fill(Rect::new(field.x, field.bottom() - 1.0, field.w, 1.0), if typing { painter.theme.accent } else { painter.theme.border });
    let hint = match ui.view {
        DebugView::Memory => "Address or expression whose memory is shown (Enter)",
        _ => "Evaluate expression (Enter) or add a watch (Ctrl+Enter)",
    };
    painter.scene.hit(input, Target::DebugInput);
    let area = Rect::new(field.x + 8.0, field.y, field.w - 16.0, field.h);
    text_field::paint(painter, area, &ui.input, FieldLook { id: FieldId::Expression, focused: typing, hint });
    painter.scene.node("debug-input", if ui.input.is_empty() { hint } else { &ui.input }, input);
}

/// What an empty tree says.
fn empty_tree_text(ide: &Ide) -> &'static str {
    let debug = &ide.debug;

    match (debug.stop.is_some(), debug.is_active()) {
        (true, _) if !debug.is_settled() => "Collecting data\u{2026}",
        (true, _) => "This frame has no variables",
        (false, true) if debug.terminal.session.is_some() => "The program runs: the Console shows what it writes, and is where you type to it",
        (false, true) => "Variables are not available while the program runs",
        (false, false) => "Click a line number to set a breakpoint, then press Shift+F9 to debug.",
    }
}

fn paint_tree(ide: &Ide, painter: &mut Painter, area: Rect) {
    painter.scene.hit(area, Target::DebugPane(DebugPane::Tree));
    painter.scene.node("debug-variables", "Variables", area);
    let lines = ide.debug_tree();
    let row = painter.metrics.row;

    if lines.is_empty() {
        let first = Rect::new(area.x, area.y + 2.0, area.w, row);
        return painter.ui_text(first, first.x + PADDING, empty_tree_text(ide), painter.theme.text_dim);
    }

    for (slot, (index, line)) in lines.iter().enumerate().skip(ide.debug.ui.tree_scroll).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * row, area.w, row);

        if place.bottom() > area.bottom() {
            break;
        }

        if ide.debug.ui.selected == Some(index) {
            painter.fill(place, if has_keys(ide, DebugPane::Tree) { painter.theme.selection } else { painter.theme.hover });
        }

        paint_tree_line(ide, painter, place, (index, *line));
    }
}

fn value_color(painter: &Painter, value: &str, changed: bool) -> Color {
    match (changed, value.chars().next()) {
        (true, _) => painter.theme.accent,
        (_, Some('"' | '\'')) => painter.theme.syntax_color("string"),
        (_, Some(first)) if first.is_ascii_digit() || first == '-' => painter.theme.syntax_color("number"),
        _ => painter.theme.text,
    }
}

fn paint_tree_line(ide: &Ide, painter: &mut Painter, place: Rect, (index, line): (usize, TreeLine)) {
    let row = ide.debug_row(line);
    let text = crate::debug::row_text(row);
    let mut x = place.x + PADDING + line.depth as f32 * INDENT;
    let target = Target::DebugLine(index);
    painter.highlight(place, &target);
    painter.scene.hit(place, target);

    if !text.arrow.is_empty() {
        let arrow = Rect::new(x - 4.0, place.y, INDENT + 4.0, place.h);
        painter.ui_text(place, x, text.arrow, painter.theme.text_dim);
        painter.scene.hit(arrow, Target::DebugArrow(index));
    }

    x += INDENT;
    let error = ide.watch_error(line);
    let scope = line.kind == TreeKind::Variables && row.depth == 0;
    let name_color = match (scope, line.kind) {
        (true, _) => painter.theme.text_dim,
        (_, TreeKind::Watches) if row.depth == 0 => painter.theme.syntax_color("function"),
        _ => painter.theme.syntax_color("constant"),
    };
    let value = error.unwrap_or(&text.value).replace(['\n', '\t'], " ");
    let value_color = if error.is_some() { painter.theme.error } else { value_color(painter, &value, row.changed) };
    let pieces = [
        (text.name.clone(), name_color),
        (if value.is_empty() && text.kind.is_empty() { String::new() } else { " = ".to_string() }, painter.theme.text_dim),
        (if text.kind.is_empty() { String::new() } else { format!("{} ", text.kind) }, painter.theme.text_dim),
        (value.clone(), value_color),
    ];

    for (piece, color) in pieces.iter().filter(|(piece, _)| !piece.is_empty()) {
        painter.ui_text(place, x, piece, *color);
        x += painter.ui_width(piece);
    }

    painter.scene.node("debug-variable", &format!("{} = {value}", text.name), place);
}

fn paint_console(ide: &Ide, painter: &mut Painter, area: Rect) {
    let debug = &ide.debug;
    let line_height = painter.metrics.line;

    if let Some(session) = debug.terminal.full_screen() {
        painter.scene.hit(area, Target::TermArea(TermPlace::Debug));
        return super::term::paint(ide, painter, (session, TermPlace::Debug));
    }

    painter.scene.hit(area, Target::DebugPane(DebugPane::Tree));
    painter.scene.node("debug-console", "Console", area);

    if debug.console.is_empty() {
        let first = Rect::new(area.x, area.y + 4.0, area.w, painter.metrics.row);
        return painter.ui_text(first, first.x + PADDING, "Output of the debugged program appears here.", painter.theme.text_dim);
    }

    for (slot, (row, text)) in debug.console.iter().enumerate().skip(debug.ui.console_scroll).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * line_height, area.w, line_height);

        if place.bottom() > area.bottom() {
            break;
        }

        super::panel::paint_colored(painter, place, (text, debug.terminal.colors_of(row)));
    }

    let typing = ide.term_focused(TermPlace::Debug);
    super::panel::paint_cursor(painter, debug.terminal.cursor, (area, debug.ui.console_scroll, typing));
}
