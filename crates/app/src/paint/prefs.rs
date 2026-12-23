//! The Preferences dialog: a movable sheet over a dimmed window, with the
//! category tree on the left and the chosen category's settings on the
//! right.

use super::painter::Painter;
use crate::ide::Ide;
use crate::modal::Modal;
use crate::prefs::{Pref, Preferences, CATEGORIES};
use crate::target::Target;
use aide_ui::{Color, Layer, Point, Rect};

const WIDTH: f32 = 780.0;
const HEIGHT: f32 = 460.0;
const TITLE: f32 = 40.0;
const TREE: f32 = 200.0;
const SECTION: f32 = 32.0;
const ROW: f32 = 30.0;
const FOOTER: f32 = 58.0;
const VALUE: f32 = 150.0;
const STEP: f32 = 24.0;

/// Size of the dialog; in a window of its own it has no title row.
pub(crate) fn size(ide: &Ide) -> Point {
    Point::new(WIDTH, if ide.modals.detached { HEIGHT - TITLE } else { HEIGHT })
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some(prefs) = &ide.prefs else {
        return;
    };
    painter.scene.set_layer(Layer::Overlay);
    let (size, window) = (size(ide), Rect::new(0.0, 0.0, ide.size.x, ide.size.y));

    if !ide.modals.detached {
        // Inside the IDE window the dialog dims what is behind it.
        painter.fill(window, Color::rgba(0, 0, 0, 120));
        painter.scene.hit(window, Target::PrefBackdrop);
    }

    let centred = Rect::new(((ide.size.x - size.x) / 2.0).round(), ((ide.size.y - size.y) / 2.0).max(8.0).round(), size.x, size.y);
    let mut frame = ide.modal_frame(Modal::Prefs, centred);
    painter.fill(frame.inset(-1.0), painter.theme.separator);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.hit(frame, Target::PrefArea);
    painter.scene.node("dialog", "Preferences", frame);

    if !ide.modals.detached {
        // A window of its own has the system's title bar instead.
        paint_title(painter, frame.take_top(TITLE));
    }

    let help = super::shortcuts::help(&prefs.shortcuts).filter(|_| prefs.category == 0 && !prefs.in_tree);
    let help = help.or_else(|| prefs.current().map(|pref| pref.describe().2)).unwrap_or_default();
    paint_footer(ide, painter, frame.take_bottom(FOOTER), help);
    let tree = frame.take_left(TREE);
    painter.fill(Rect::new(tree.right() - 1.0, tree.y, 1.0, tree.h), painter.theme.separator);
    paint_tree(painter, tree, prefs);
    paint_settings(ide, painter, frame, prefs);
    painter.scene.set_layer(Layer::Base);
}

/// The title bar: drag it to move the dialog.
fn paint_title(painter: &mut Painter, bar: Rect) {
    painter.fill(bar, painter.theme.toolbar_bg);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), painter.theme.separator);
    painter.ui_text(bar, bar.x + 18.0, "Preferences", painter.theme.text);
    painter.scene.hit(bar, Target::ModalTitle(Modal::Prefs));
    let close = Rect::new(bar.right() - 34.0, bar.y + 7.0, 26.0, 26.0);
    painter.ui_text_centered(close, "\u{00D7}", painter.theme.text_dim);
    painter.widget(close, Target::PrefClose, "button", "Close preferences");
}

fn paint_tree(painter: &mut Painter, tree: Rect, prefs: &Preferences) {
    let mut y = tree.y + 8.0;

    for (index, category) in CATEGORIES.iter().enumerate() {
        let row = Rect::new(tree.x, y, tree.w - 1.0, ROW - 4.0);

        if prefs.category == index {
            painter.fill(row, if prefs.in_tree { painter.theme.selection } else { painter.theme.hover });
        }

        let color = if category.depth == 0 { painter.theme.text } else { painter.theme.text_dim };
        painter.ui_text(row, row.x + 16.0 + category.depth as f32 * 18.0, category.label, color);
        painter.widget(row, Target::PrefCategory(index), "category", category.label);
        y += ROW - 4.0;
    }
}

fn paint_settings(ide: &Ide, painter: &mut Painter, mut area: Rect, prefs: &Preferences) {
    let mut section = "";

    for (position, pref) in prefs.shown().into_iter().enumerate() {
        let (name, ..) = pref.describe();

        if name != section {
            section = name;
            let header = area.take_top(SECTION);
            painter.ui_text(Rect::new(header.x, header.y + 8.0, header.w, header.h - 8.0), header.x + 18.0, &name.to_uppercase(), painter.theme.accent);
        }

        let focused = !prefs.in_tree && prefs.selected == position && prefs.shortcuts.selected.is_none();
        paint_row(ide, painter, area.take_top(ROW), (pref, focused));
    }

    if prefs.category == 0 {
        super::shortcuts::paint(ide, painter, area, (&prefs.shortcuts, !prefs.in_tree));
    }
}

fn paint_row(ide: &Ide, painter: &mut Painter, row: Rect, (pref, focused): (Pref, bool)) {
    let (_, label, _) = pref.describe();
    let value = ide.pref_value(pref);
    let index = Pref::ALL.iter().position(|other| *other == pref).unwrap_or(0);

    if focused {
        painter.fill(row, painter.theme.line_highlight);
    }

    painter.ui_text(row, row.x + 30.0, label, painter.theme.text);
    painter.widget(row, Target::PrefRow(index), "preference", &format!("{label}: {value}"));
    let control = Rect::new(row.right() - 18.0 - VALUE - STEP * 2.0, row.y + 4.0, VALUE + STEP * 2.0, row.h - 8.0);

    match pref.is_stepped() {
        true => paint_stepper(painter, control, (index, &value)),
        false => paint_switch(painter, control, value == "On"),
    }
}

/// `‹ value ›`: the arrows step back and forth through the values.
fn paint_stepper(painter: &mut Painter, mut control: Rect, (index, value): (usize, &str)) {
    let back = control.take_left(STEP);
    let forth = control.take_right(STEP);
    painter.fill(control, painter.theme.editor_bg);
    painter.ui_text_centered(control, value, painter.theme.text);

    for (button, glyph, forward) in [(back, "\u{2039}", false), (forth, "\u{203A}", true)] {
        painter.fill(button, painter.theme.hover);
        painter.ui_text_centered(button, glyph, painter.theme.text);
        let label = if forward { "Next value" } else { "Previous value" };
        painter.widget(button, Target::PrefStep { row: index, forward }, "button", label);
    }
}

fn paint_switch(painter: &mut Painter, control: Rect, on: bool) {
    let pill = Rect::new(control.right() - 52.0, control.y, 52.0, control.h);
    painter.fill(pill, if on { painter.theme.accent } else { painter.theme.hover });
    let color = if on { Color::rgb(255, 255, 255) } else { painter.theme.text_dim };
    painter.ui_text_centered(pill, if on { "On" } else { "Off" }, color);
}

fn paint_footer(ide: &Ide, painter: &mut Painter, mut footer: Rect, text: &str) {
    painter.fill(Rect::new(footer.x, footer.y, footer.w, 1.0), painter.theme.separator);
    let help = footer.take_top(footer.h / 2.0 + 2.0);
    painter.ui_text(Rect::new(help.x, help.y + 6.0, help.w, help.h - 6.0), help.x + 18.0, text, painter.theme.text);
    let file = ide.services.user_dir.as_ref().map(|dir| format!("{dir}/settings.toml")).unwrap_or_else(|| "nowhere: no user folder".to_string());
    let note = format!("Saved to {file}; shortcuts go to keymap.toml beside it.");
    let version = format!("AIDE {}", crate::VERSION);
    let mut line = Rect::new(footer.x, footer.y, footer.w, footer.h - 6.0);
    let corner = line.take_right(painter.ui_width(&version) + 18.0);
    painter.ui_text(corner, corner.x, &version, painter.theme.text_dim);
    painter.scene.node("label", &version, corner);
    // A long path ends before the version.
    line.take_right(12.0);
    painter.ui_text(line, line.x + 18.0, &note, painter.theme.text_dim);
}
