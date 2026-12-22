//! Paints the Agent page: who the agent is, the conversation, and the
//! message field; before an agent is chosen, the agents found here.

use super::painter::Painter;
use crate::agent::wrap;
use crate::agent_page::INPUT_LINES;
use crate::ide::{Focus, Ide};
use crate::panels::{PanelLine, Tone};
use crate::target::Target;
use aide_ui::{Color, Point, Rect, TextSpan};

const PADDING: f32 = 12.0;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let rects = ide.agent.page.rects;
    painter.fill(rects.area, painter.theme.editor_bg);
    painter.scene.hit(rects.area, Target::AgentArea);
    paint_header(ide, painter, rects.header);

    if let Some(session) = &ide.agent.term.session {
        return super::agent_term::paint(ide, painter, session);
    }

    match ide.agent.transcript.is_empty() && !ide.agent.is_running() {
        true => paint_choices(ide, painter, rects.body),
        false => paint_conversation(ide, painter, rects.body),
    }

    paint_input(ide, painter, rects.input);
}

/// A text button of the header; returns its width.
pub(super) fn header_button(painter: &mut Painter, at: Point, height: f32, button: (&str, &str, Color)) -> f32 {
    let (label, command, color) = button;
    let width = painter.ui_width(label) + 2.0 * PADDING;
    let area = Rect::new(at.x, at.y + 4.0, width, height - 9.0);
    painter.ui_text_centered(area, label, color);
    painter.widget(area, Target::Command(command.into()), "button", label);
    width
}

fn paint_header(ide: &Ide, painter: &mut Painter, header: Rect) {
    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
    let theme = painter.theme;
    let name = format!("{} \u{25BE}", ide.agent_name());
    let mut x = header.x + PADDING;
    x += header_button(painter, Point::new(x, header.y), header.h, (&name, "agent.choose", theme.text)) + PADDING;
    let agent = &ide.agent;
    let terminal = agent.term.session.as_ref().map(|session| session.status());
    let (status, color) = match (agent.is_running(), agent.is_ready(), agent.is_busy()) {
        _ if terminal.is_some() => (terminal.as_deref().unwrap_or_default(), if agent.is_running() { theme.success } else { theme.text_dim }),
        (false, _, _) => ("not started", theme.text_dim),
        (true, false, _) => ("starting\u{2026}", theme.warning),
        (true, true, true) => ("working\u{2026}", theme.warning),
        (true, true, false) => ("ready", theme.success),
    };
    painter.ui_text(header, x, status, color);
    painter.scene.node("agent-status", status, Rect::new(x, header.y, painter.ui_width(status), header.h));
    let buttons = [("\u{21BB} New session", "agent.restart", theme.text), ("\u{25A0} Stop", "agent.stop", theme.error)];
    let mut right = header.right() - PADDING;

    for button in buttons.into_iter().rev().filter(|_| agent.is_running() || terminal.is_some()) {
        right -= painter.ui_width(button.0) + 2.0 * PADDING;
        header_button(painter, Point::new(right, header.y), header.h, button);
    }
}

fn tone_color(painter: &Painter, tone: Tone) -> Color {
    match tone {
        Tone::Normal => painter.theme.text,
        Tone::Dim => painter.theme.text_dim,
        Tone::Error => painter.theme.error,
        Tone::Warning => painter.theme.warning,
        Tone::Link => painter.theme.accent,
        Tone::Good => painter.theme.success,
    }
}

fn paint_row(painter: &mut Painter, place: Rect, line: &PanelLine) {
    let color = tone_color(painter, line.tone);
    painter.code_line(Point::new(place.x, place.y), place, vec![TextSpan { text: line.text.replace('\t', "    "), color }]);
}

fn paint_conversation(ide: &Ide, painter: &mut Painter, body: Rect) {
    let line = painter.metrics.line;
    let rows = ide.agent_page_rows();

    for (slot, (index, (row, option))) in rows.iter().enumerate().skip(ide.agent.page.scroll).enumerate() {
        let place = Rect::new(body.x, body.y + slot as f32 * line, body.w, line);

        if place.bottom() > body.bottom() {
            break;
        }

        paint_row(painter, place, row);

        if option.is_some() || row.location.is_some() {
            painter.widget(place, Target::AgentRow(index), "agent-row", &row.text);
        } else {
            painter.scene.node("agent-line", &row.text, place);
        }
    }
}

/// Before a conversation: the agents that can be started here.
fn paint_choices(ide: &Ide, painter: &mut Painter, body: Rect) {
    let row = painter.metrics.row;
    let mut y = body.y + row;
    let text = |painter: &mut Painter, y: f32, text: &str, color: Color| painter.ui_text(Rect::new(body.x, y, body.w, row), body.x, text, color);
    let choices = ide.agent_choices();
    let heading = if choices.is_empty() { "No coding agent was found on this computer." } else { "Choose a coding agent to work with in this project:" };
    text(painter, y, heading, painter.theme.text);
    y += row * 1.5;

    for (index, choice) in choices.iter().enumerate() {
        let place = Rect::new(body.x, y, body.w, row);
        painter.ui_text(place, body.x + PADDING, &choice.title(), painter.theme.accent);
        painter.ui_text(place, body.x + PADDING + 210.0, &choice.note, painter.theme.text_dim);
        painter.widget(place, Target::AgentChoice(index), "agent-choice", &choice.title());
        y += row;
    }

    y += row * 0.5;
    let width = ((body.w / painter.metrics.cell) as usize).max(20);
    let others = format!("Not found here: {}.", ide.agents_not_found().join(", "));
    let custom = "Any other agent, or other options: set `command` under [agent] in settings.toml, with `terminal = true` to run it in a terminal.";

    for line in wrap(&others, width).into_iter().chain(wrap(custom, width)) {
        text(painter, y, &line, painter.theme.text_dim);
        y += row;
    }
}

/// The message being typed, wrapped; its last lines when it is long.
fn input_lines(ide: &Ide, columns: usize) -> Vec<String> {
    let lines = wrap(&format!("{}\u{2588}", ide.agent.input), columns.max(1));
    lines[lines.len().saturating_sub(INPUT_LINES)..].to_vec()
}

fn paint_input(ide: &Ide, painter: &mut Painter, input: Rect) {
    let focused = ide.focus == Focus::Panel("agent".into());
    let edge = if focused { painter.theme.accent } else { painter.theme.border };
    painter.fill(input, edge);
    painter.fill(Rect::new(input.x + 1.0, input.y + 1.0, input.w - 2.0, input.h - 2.0), painter.theme.panel_bg);
    painter.scene.hit(input, Target::AgentInput);
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);
    let inner = Rect::new(input.x + PADDING, input.y + 8.0, input.w - 2.0 * PADDING, input.h - 16.0);
    let hint = match (ide.agent.is_busy(), ide.agent_command().is_some()) {
        (true, _) => "The agent is working\u{2026} (Escape cancels)".to_string(),
        (false, true) => format!("Message {} \u{2014} Enter sends", ide.agent_name()),
        (false, false) => "Choose an agent above, then type a message \u{2014} Enter sends".to_string(),
    };

    if ide.agent.input.is_empty() && !focused || ide.agent.input.is_empty() && ide.agent.is_busy() {
        painter.code_line(Point::new(inner.x, inner.y), inner, vec![TextSpan { text: hint.clone(), color: painter.theme.text_dim }]);
        painter.scene.node("agent-input", &hint, input);
        return;
    }

    for (slot, text) in input_lines(ide, (inner.w / cell) as usize).into_iter().enumerate() {
        painter.code_line(Point::new(inner.x, inner.y + slot as f32 * line), inner, vec![TextSpan { text, color: painter.theme.text }]);
    }

    painter.scene.node("agent-input", &ide.agent.input, input);
}
