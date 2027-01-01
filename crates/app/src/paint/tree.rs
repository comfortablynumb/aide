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
        let rect = Rect::new(panel.x, panel.y + slot as f32 * painter.metrics.row, panel.w - 1.0, painter.metrics.row);
        paint_row(ide, painter, (rect, rect.intersect(&panel)), row);
    }
}

/// The last row may be in view only in part: `shown` of `rect`.
fn paint_row(ide: &Ide, painter: &mut Painter, (rect, shown): (Rect, Rect), row: &TreeRow) {
    if ide.tree.selected.as_deref() == Some(row.path.as_str()) {
        let color = if ide.focus == Focus::Tree { painter.theme.selection } else { painter.theme.hover };
        painter.fill(shown, color);
    }

    let x = rect.x + 8.0 + row.depth as f32 * INDENT;
    let square = |x: f32| (Rect::new(x, rect.y, 16.0, rect.h), shown);

    // Drawn from pixels, not from a font: a system font may lack them.
    if row.is_dir {
        let chevron = if row.expanded { Icon::ChevronDown } else { Icon::ChevronRight };
        painter.cut_icon(square(x - 3.0), chevron, painter.theme.text_dim);
    }

    let icon = match (row.is_dir, row.expanded) {
        (true, true) => Icon::OpenFolder,
        (true, false) => Icon::Folder,
        (false, _) => Icon::File,
    };
    painter.cut_icon(square(x + 12.0), icon, icon_color(row, painter));
    painter.cut_text((rect, shown), x + 34.0, &row.name, painter.theme.text);
    let role = if row.is_dir { "folder" } else { "file" };
    painter.widget(shown, Target::TreeRow(row.path.clone()), role, &row.name);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use crate::test_ui::click;
    use aide_workspace::MemoryFs;

    fn row_of(ide: &Ide, name: &str) -> Option<Rect> {
        ide.scene.nodes.iter().find(|node| node.role == "file" && node.label == name).map(|node| node.rect)
    }

    #[test]
    fn a_row_that_fits_only_in_part_keeps_its_place_and_opens() {
        let files = (0..60).fold(MemoryFs::new(), |files, index| files.with_file(&format!("/w/f{index:02}.txt"), "text"));
        let mut ide = Ide::new(test_services(files));
        ide.open_folder("/w").unwrap();
        ide.paint();
        let (first, height) = (row_of(&ide, "f00.txt").unwrap(), ide.metrics.row);
        let (index, cut) = (0..60).find_map(|index| Some((index, row_of(&ide, &format!("f{index:02}.txt")).filter(|row| row.h < height)?))).expect("a cut row");
        let text = ide.scene.texts.iter().find(|text| text.spans.iter().any(|span| span.text == format!("f{index:02}.txt"))).unwrap();
        let top = ide.scene.texts.iter().find(|text| text.spans.iter().any(|span| span.text == "f00.txt")).unwrap().origin.y - first.y;
        assert_eq!((text.origin.y - cut.y, text.clip), (top, cut), "as far down in its row as the others");
        let beyond = |rect: &Rect| rect.y >= cut.y && rect.bottom() > cut.bottom() && rect.right() <= cut.right() && rect.h == 1.0;
        assert!(!ide.scene.rects.iter().any(|drawn| beyond(&drawn.rect)), "no pixel of its icon is below the panel");
        click(&mut ide, Target::TreeRow(format!("/w/f{index:02}.txt")), 1);
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some(format!("/w/f{index:02}.txt").as_str()));
    }
}
