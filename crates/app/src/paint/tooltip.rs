//! The tooltip of the control under the mouse, drawn above everything.

use super::painter::Painter;
use crate::ide::Ide;
use aide_ui::{Layer, Rect};

const MAX_WIDTH: f32 = 560.0;
const PADDING: f32 = 9.0;
const LINE: f32 = 19.0;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some((text, pointer)) = ide.tooltip().zip(ide.input.pointer) else {
        return;
    };
    painter.scene.set_layer(Layer::Tooltip);
    let lines: Vec<&str> = text.lines().collect();
    let widest = lines.iter().map(|line| painter.ui_width(line)).fold(0.0, f32::max);
    let width = (widest + PADDING * 2.0).min(MAX_WIDTH);
    let height = lines.len() as f32 * LINE + PADDING;
    // Below and right of the pointer; moved back in at the window's edges.
    let x = (pointer.x + 12.0).min(ide.size.x - width - 4.0).max(4.0);
    let below = pointer.y + 20.0;
    let y = if below + height > ide.size.y - 4.0 { pointer.y - height - 8.0 } else { below };
    let frame = Rect::new(x.round(), y.max(4.0).round(), width, height);
    painter.fill(frame.inset(-1.0), painter.theme.separator);
    painter.fill(frame, painter.theme.toolbar_bg);
    painter.scene.node("tooltip", &text, frame);

    for (index, line) in lines.iter().enumerate() {
        let row = Rect::new(frame.x, frame.y + PADDING / 2.0 + index as f32 * LINE, frame.w - PADDING, LINE);
        let color = if index == 0 { painter.theme.text } else { painter.theme.text_dim };
        painter.ui_text(row, frame.x + PADDING, line, color);
    }

    painter.scene.set_layer(Layer::Base);
}
