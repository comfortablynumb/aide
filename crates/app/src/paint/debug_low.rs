//! Paints what lies below the source in the Debug tool window: memory,
//! machine code and registers.

use super::painter::Painter;
use crate::debug::{letter_of, DebugPane, ROW_BYTES};
use crate::ide::Ide;
use crate::target::Target;
use aide_dap::Instruction;
use aide_ui::{Color, Point, Rect, TextSpan};

const PADDING: f32 = 10.0;
/// Letters kept for the bytes of an instruction.
const BYTES_WIDTH: usize = 24;

fn note(painter: &mut Painter, area: Rect, text: &str) {
    let first = Rect::new(area.x, area.y + 4.0, area.w, painter.metrics.row);
    painter.ui_text(first, first.x + PADDING, text, painter.theme.text_dim);
}

/// The rows of code height that fit in `area`.
fn rows(painter: &Painter, area: Rect) -> impl Iterator<Item = Rect> {
    let height = painter.metrics.line;
    let count = (area.h / height).max(0.0) as usize;
    (0..count).map(move |slot| Rect::new(area.x, area.y + slot as f32 * height, area.w, height))
}

fn code(painter: &mut Painter, place: Rect, spans: Vec<TextSpan>) {
    painter.code_line(Point::new(place.x + PADDING, place.y), place, spans);
}

fn span(text: String, color: Color) -> TextSpan {
    TextSpan { text, color }
}

/// Adds `text` to the last span when that has the same colour.
fn push(spans: &mut Vec<TextSpan>, text: &str, color: Color) {
    match spans.last_mut().filter(|last| last.color == color) {
        Some(last) => last.text.push_str(text),
        None => spans.push(span(text.to_string(), color)),
    }
}

pub(super) fn paint_memory(ide: &Ide, painter: &mut Painter, area: Rect) {
    painter.scene.hit(area, Target::DebugPane(DebugPane::Memory));
    painter.scene.node("debug-memory", "Memory", area);
    let memory = &ide.debug.low.memory;

    if let Some(error) = &memory.error {
        return note(painter, area, error);
    }

    if memory.place.is_none() || ide.debug.stop.is_none() {
        return note(painter, area, "Type an address or an expression above while the program is paused, or choose Show in Memory on a variable.");
    }

    let (first, count) = (memory.bytes.address, memory.bytes.bytes.len().div_ceil(ROW_BYTES as usize));

    for (slot, place) in rows(painter, area).take(count).enumerate() {
        let address = first.saturating_add(slot as u64 * ROW_BYTES);
        let spans = memory_spans(ide, painter, address);
        code(painter, place, spans);
    }
}

/// A row of memory; bytes that differ from the previous stop stand out.
fn memory_spans(ide: &Ide, painter: &Painter, address: u64) -> Vec<TextSpan> {
    let (memory, theme) = (&ide.debug.low.memory, painter.theme);
    let mut spans = vec![span(format!("{address:#018x}  "), theme.text_dim)];
    let mut letters = String::from(" ");

    for at in (0..ROW_BYTES).map(|offset| address.saturating_add(offset)) {
        let byte = memory.bytes.byte(at);
        let changed = byte.is_some() && memory.before.byte(at).is_some_and(|before| Some(before) != byte);
        let color = match (changed, byte) {
            (true, _) => theme.accent,
            (false, None | Some(0)) => theme.text_dim,
            _ => theme.text,
        };
        push(&mut spans, &byte.map_or("?? ".to_string(), |byte| format!("{byte:02x} ")), color);
        letters.push(letter_of(byte));
    }

    push(&mut spans, &letters, theme.syntax_color("string"));
    spans
}

pub(super) fn paint_code(ide: &Ide, painter: &mut Painter, area: Rect) {
    painter.scene.hit(area, Target::DebugPane(DebugPane::Code));
    painter.scene.node("debug-code", "Disassembly", area);
    let view = &ide.debug.low.code;

    if let Some(error) = &view.error {
        return note(painter, area, error);
    }

    if view.items.is_empty() {
        let text = if ide.debug.stop.is_some() { "Reading the machine code\u{2026}" } else { "The machine code appears here when the program pauses." };
        return note(painter, area, text);
    }

    let current = ide.current_instruction();

    for (place, (index, item)) in rows(painter, area).zip(view.items.iter().enumerate().skip(view.scroll)) {
        let target = Target::DebugInstruction(index);

        if current == Some(item.address) {
            painter.fill(place, painter.theme.selection);
        }

        painter.highlight(place, &target);
        painter.scene.hit(place, target);
        let before = index.checked_sub(1).map(|before| &view.items[before]);
        let spans = instruction_spans(painter, item, before);
        painter.scene.node("debug-instruction", &item.text, place);
        code(painter, place, spans);
    }
}

/// An instruction, and its source line where that is another one than
/// that of the instruction before.
fn instruction_spans(painter: &Painter, item: &Instruction, before: Option<&Instruction>) -> Vec<TextSpan> {
    let theme = painter.theme;
    let (name, operands) = item.text.split_once(char::is_whitespace).unwrap_or((&item.text, ""));
    let mut spans = vec![
        span(format!("{:#018x}  ", item.address), theme.text_dim),
        span(format!("{:BYTES_WIDTH$} ", crate::util::truncate(&item.bytes, BYTES_WIDTH)), theme.text_dim),
        span(format!("{name:8}"), theme.syntax_color("keyword")),
        span(operands.trim().to_string(), theme.text),
    ];
    let moved = before.is_none_or(|before| (before.line, &before.path) != (item.line, &item.path));

    if let Some(path) = item.path.as_deref().filter(|_| moved) {
        let file = path.rsplit('/').next().unwrap_or(path);
        spans.push(span(format!("  ; {file}:{}", item.line), theme.syntax_color("comment")));
    }

    if !item.symbol.is_empty() && before.is_none_or(|before| before.symbol != item.symbol) {
        spans.push(span(format!("  {}", item.symbol), theme.syntax_color("function")));
    }

    spans
}

pub(super) fn paint_registers(ide: &Ide, painter: &mut Painter, area: Rect) {
    painter.scene.hit(area, Target::DebugPane(DebugPane::Registers));
    painter.scene.node("debug-registers", "Registers", area);
    painter.fill(Rect::new(area.x, area.y, 1.0, area.h), painter.theme.border);
    let low = &ide.debug.low;

    if low.registers.is_empty() {
        return note(painter, area, "Registers");
    }

    for (place, register) in rows(painter, area).zip(low.registers.iter().skip(low.registers_scroll)) {
        let theme = painter.theme;
        let color = if register.changed { theme.accent } else { theme.text };
        let spans = vec![span(format!("{:8}", register.name), theme.syntax_color("constant")), span(register.value.clone(), color)];
        code(painter, place, spans);
    }
}
