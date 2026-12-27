use super::icons::Icon;
use super::painter::Painter;
use crate::ide::{Focus, Ide};
use crate::target::Target;
use crate::tree::TreeRow;
use aide_ui::{Color, DockSide, Rect};
use aide_workspace::extension_of;

const INDENT: f32 = 16.0;
const HEADER: f32 = 30.0;

/// Paints the Project tool window when it is the visible left panel.
pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some(mut panel) = ide.geometry.dock.panel(DockSide::Left).filter(|_| ide.dock.is_visible("project")) else {
        return;
    };
    let header = panel.take_top(HEADER);
    painter.ui_text(header, header.x + 12.0, "Project", painter.theme.text);
    painter.scene.hit(panel, Target::TreeArea);
    painter.scene.node("tool-window", "project", panel);
    let Some(workspace) = &ide.workspace else {
        let row = Rect::new(panel.x, panel.y, panel.w, painter.metrics.row);
        painter.ui_text(row, panel.x + 12.0, "Open a folder to see its files", painter.theme.text_dim);
        return;
    };
    let rows = ide.tree.rows(&workspace.index);
    let visible = (panel.h / painter.metrics.row).ceil() as usize;
    let first = ide.tree.scroll.min(rows.len().saturating_sub(1));

    for (slot, row) in rows.iter().skip(first).take(visible).enumerate() {
        let rect = Rect::new(panel.x, panel.y + slot as f32 * painter.metrics.row, panel.w - 1.0, painter.metrics.row).intersect(&panel);
        paint_row(ide, painter, rect, row);
    }
}

fn paint_row(ide: &Ide, painter: &mut Painter, rect: Rect, row: &TreeRow) {
    if ide.tree.selected.as_deref() == Some(row.path.as_str()) {
        let color = if ide.focus == Focus::Tree { painter.theme.selection } else { painter.theme.hover };
        painter.fill(rect, color);
    }

    let x = rect.x + 8.0 + row.depth as f32 * INDENT;

    // A row cut off by the edge of the panel has no room for them.
    if rect.h < 16.0 || x + 28.0 > rect.right() {
        painter.ui_text(rect, x + 34.0, &row.name, painter.theme.text);
        return;
    }

    // Drawn from pixels, not from a font: a system font may lack them.
    if row.is_dir {
        let chevron = if row.expanded { Icon::ChevronDown } else { Icon::ChevronRight };
        painter.icon(Rect::new(x - 3.0, rect.y, 16.0, rect.h), chevron, painter.theme.text_dim);
    }

    let icon = match (row.is_dir, row.expanded) {
        (true, true) => Icon::OpenFolder,
        (true, false) => Icon::Folder,
        (false, _) => Icon::File,
    };
    painter.icon(Rect::new(x + 12.0, rect.y, 16.0, rect.h), icon, icon_color(row, painter));
    painter.ui_text(rect, x + 34.0, &row.name, painter.theme.text);
    let role = if row.is_dir { "folder" } else { "file" };
    painter.widget(rect, Target::TreeRow(row.path.clone()), role, &row.name);
}

fn icon_color(row: &TreeRow, painter: &Painter) -> Color {
    if row.is_dir {
        return painter.theme.readable(Color::hex(0xc9a55a));
    }

    let color = match extension_of(&row.name).as_str() {
        "rs" => Color::hex(0xdea584),
        "go" => Color::hex(0x00add8),
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Color::hex(0x659ad2),
        "toml" | "json" | "yaml" | "yml" => Color::hex(0xb3ae60),
        "md" => Color::hex(0x5fad65),
        "sql" => Color::hex(0xd08fd0),
        _ => return painter.theme.gutter_text,
    };
    painter.theme.readable(color)
}
