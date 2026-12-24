//! Window chrome: toolbar, tool window stripes, splitters and status bar.

use super::icons::Icon;
use super::painter::Painter;
use crate::ide::{Focus, Ide};
use crate::target::Target;
use aide_text::RopeExt;
use aide_ui::{DockSide, Layer, Rect, STRIPE_WIDTH};

/// How wide the strip is that the mouse resizes a panel by.
const SPLITTER: f32 = 8.0;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let dock = ide.geometry.dock;
    painter.fill(dock.toolbar, painter.theme.toolbar_bg);
    painter.fill(dock.status_bar, painter.theme.toolbar_bg);
    painter.fill(dock.left_stripe, painter.theme.toolbar_bg);
    painter.fill(dock.right_stripe, painter.theme.toolbar_bg);
    paint_toolbar(ide, painter, dock.toolbar);
    paint_stripe(ide, painter, dock.left_stripe, DockSide::Left);
    paint_stripe(ide, painter, dock.right_stripe, DockSide::Right);
    paint_bottom_toggle(ide, painter, dock.left_stripe);
    paint_status(ide, painter, dock.status_bar);

    for side in DockSide::ALL {
        if let Some(panel) = dock.panel(side) {
            painter.scene.set_layer(ide.side_layer(side));
            painter.fill(panel, painter.theme.panel_bg);
            painter.scene.set_layer(Layer::Base);
        }
    }

    painter.fill(Rect::new(0.0, dock.toolbar.bottom() - 1.0, dock.toolbar.w, 1.0), painter.theme.border);
    painter.fill(Rect::new(0.0, dock.status_bar.y, dock.status_bar.w, 1.0), painter.theme.border);
}

fn paint_toolbar(ide: &Ide, painter: &mut Painter, toolbar: Rect) {
    let name = ide.workspace.as_ref().map(|workspace| aide_workspace::file_name_of(&workspace.root).to_string());
    let title = name.unwrap_or_else(|| "No folder open".to_string());
    let badge = Rect::new(toolbar.x + 10.0, toolbar.y + 9.0, 22.0, 22.0);
    painter.fill(badge, painter.theme.accent);
    let initial: String = title.chars().take(1).flat_map(char::to_uppercase).collect();
    painter.ui_text_centered(badge, &initial, aide_ui::Color::rgb(255, 255, 255));
    painter.ui_text(toolbar, badge.right() + 8.0, &title, painter.theme.text);
    painter.scene.node("toolbar", &title, toolbar);
    // Beside the name: open another project, or a file.
    let open = Rect::new(badge.right() + 8.0 + painter.ui_width(&title) + 8.0, toolbar.y + 6.0, 28.0, 28.0);
    painter.icon(open, Icon::OpenFolder, painter.theme.text_dim);
    painter.widget(open, Target::Command("project.open_menu".into()), "button", "Open a project or a file");
    let mut x = toolbar.right() - 16.0;
    let running = ide.run.running.is_some() || ide.debug.is_active();
    let stop_color = if running { painter.theme.error } else { painter.theme.gutter_text };
    let buttons = [
        (Icon::Settings, "settings.preferences", "Preferences", painter.theme.text_dim),
        (Icon::Search, "search.everywhere", "Search Everywhere", painter.theme.text_dim),
        (Icon::Stop, "run.stop", "Stop", stop_color),
        (Icon::Build, "run.build", "Build Project", painter.theme.warning),
        (Icon::Profile, "profile.start", "Profile", painter.theme.warning),
        (Icon::Debug, "debug.start", "Debug", painter.theme.success),
        (Icon::Run, "run.run", "Run", painter.theme.success),
    ];

    for (icon, command, label, color) in buttons {
        // Preferences, search and the run group each stand apart.
        if matches!(command, "search.everywhere" | "run.stop") {
            x -= 9.0;
            painter.fill(Rect::new(x, toolbar.y + 10.0, 1.0, 20.0), painter.theme.separator);
            x -= 8.0;
        }

        x -= 30.0;
        let button = Rect::new(x, toolbar.y + 6.0, 28.0, 28.0);
        painter.icon(button, icon, color);
        painter.widget(button, Target::Command(command.into()), "button", label);
    }

    paint_config_chooser(ide, painter, toolbar, x - 10.0);
}

/// The run configuration selector, right-aligned at `right`.
fn paint_config_chooser(ide: &Ide, painter: &mut Painter, toolbar: Rect, right: f32) {
    let name = match (&ide.run.running, ide.run.current()) {
        (Some(running), _) => format!("{} \u{2026}", running.name),
        (None, Some(config)) => config.name.clone(),
        (None, None) => "No configuration".to_string(),
    };
    let label = format!("{name} \u{25BE}");
    let width = painter.ui_width(&label) + 20.0;
    let chooser = Rect::new(right - width, toolbar.y + 7.0, width, 26.0);
    painter.fill(chooser, painter.theme.hover);
    painter.fill(Rect::new(chooser.x - 9.0, toolbar.y + 10.0, 1.0, 20.0), painter.theme.separator);
    painter.ui_text_centered(chooser, &label, painter.theme.text);
    painter.widget(chooser, Target::Command("run.configuration_menu".into()), "run-configuration", &name);
}

/// Draws the buttons of one side's tool windows from the top of a stripe.
fn paint_stripe(ide: &Ide, painter: &mut Painter, stripe: Rect, side: DockSide) {
    for (index, id) in ide.dock.area(side).windows.iter().enumerate() {
        let button = Rect::new(stripe.x, stripe.y + index as f32 * STRIPE_WIDTH, STRIPE_WIDTH, STRIPE_WIDTH).inset(5.0);
        paint_stripe_button(ide, painter, button, id);
    }
}

/// The one button for the bottom tool windows: it opens or closes their
/// panel, whose tabs choose the window.
fn paint_bottom_toggle(ide: &Ide, painter: &mut Painter, stripe: Rect) {
    let button = Rect::new(stripe.x, stripe.bottom() - STRIPE_WIDTH, STRIPE_WIDTH, STRIPE_WIDTH).inset(5.0);
    let open = ide.dock.area(DockSide::Bottom).visible().is_some();

    if open {
        painter.fill(button, painter.theme.accent);
    }

    let color = if open { aide_ui::Color::rgb(255, 255, 255) } else { painter.theme.text_dim };
    painter.icon(button, Icon::BottomPanel, color);
    painter.widget(button, Target::Command("window.toggle_bottom".into()), "button", "Toggle bottom tool windows");
}

fn paint_stripe_button(ide: &Ide, painter: &mut Painter, button: Rect, id: &str) {
    let visible = ide.dock.is_visible(id);

    if visible {
        painter.fill(button, painter.theme.accent);
    }

    let color = if visible { aide_ui::Color::rgb(255, 255, 255) } else { painter.theme.text_dim };

    match stripe_icon(id) {
        Some(icon) => painter.icon(button, icon, color),
        None => painter.ui_text_centered(button, &id.chars().take(1).flat_map(char::to_uppercase).collect::<String>(), color),
    }

    painter.widget(button, Target::Stripe(id.to_string()), "tool-window-button", id);
}

/// The icon of a known tool window; the others show their initial letter.
fn stripe_icon(id: &str) -> Option<Icon> {
    let icon = match id {
        "project" => Icon::Folder,
        "run" => Icon::Run,
        "problems" => Icon::Problems,
        "usages" => Icon::Search,
        "debug" => Icon::Debug,
        "terminal" => Icon::Terminal,
        "git" => Icon::Branch,
        _ => return None,
    };
    Some(icon)
}

/// The edges the docked panels are resized by, drawn after what the
/// panels hold so that the mouse reaches them: a line, in the accent
/// colour and thicker while the mouse is on it or drags it.
pub(super) fn paint_splitters(ide: &Ide, painter: &mut Painter) {
    for side in DockSide::ALL {
        let Some(panel) = ide.geometry.dock.panel(side) else {
            continue;
        };
        let across = |at: f32, thick: f32| match side {
            DockSide::Left => Rect::new(panel.right() - at - thick, panel.y, thick, panel.h),
            DockSide::Right => Rect::new(panel.x + at, panel.y, thick, panel.h),
            DockSide::Bottom => Rect::new(panel.x, panel.y + at, panel.w, thick),
        };
        let target = Target::Splitter(side);
        let active = painter.hot == Some(&target) || ide.input.dragging.as_ref() == Some(&target);
        painter.scene.set_layer(ide.side_layer(side));

        match active {
            true => painter.fill(across(0.0, 3.0), painter.theme.accent),
            false => painter.fill(across(0.0, 1.0), painter.theme.border),
        }

        painter.scene.hit(across(-SPLITTER / 2.0, SPLITTER), target);
        painter.scene.set_layer(Layer::Base);
    }
}

/// Draws the memory reading at the right end of the status bar and
/// returns where the text left of it may end.
fn paint_memory(ide: &Ide, painter: &mut Painter, bar: Rect) -> f32 {
    let Some(label) = ide.os.memory.label() else {
        return bar.right() - 14.0;
    };
    let width = painter.ui_width(&label) + 16.0;
    let meter = Rect::new(bar.right() - width - 6.0, bar.y + 2.0, width, bar.h - 3.0);
    painter.ui_text_centered(meter, &label, painter.theme.text_dim);
    painter.widget(meter, Target::MemoryMeter, "status-memory", &label);
    meter.x - 12.0
}

/// The notice of a newer version, left of `right`; returns where the
/// text left of it may end.
fn paint_update(ide: &Ide, painter: &mut Painter, (bar, right): (Rect, f32)) -> f32 {
    let Some(version) = &ide.os.updates.offered else {
        return right;
    };
    let label = format!("AIDE {version} is available");
    let width = painter.ui_width(&label) + 16.0;
    let button = Rect::new(right - width, bar.y + 2.0, width, bar.h - 3.0);
    painter.ui_text_centered(button, &label, painter.theme.accent);
    painter.widget(button, Target::Command("help.update_menu".into()), "button", &label);
    button.x - 12.0
}

/// Between the parts of the status bar.
const GAP: &str = "    ";

fn paint_status(ide: &Ide, painter: &mut Painter, bar: Rect) {
    painter.ui_text(bar, bar.x + 12.0, &ide.status, painter.theme.text_dim);
    painter.scene.node("status", &ide.status, bar);
    let right = paint_memory(ide, painter, bar);
    let right = paint_update(ide, painter, (bar, right));
    let shown = ide.editors.active_document().filter(|document| !document.is_picture());
    let Some((document, view)) = shown.zip(ide.editors.active_view()) else {
        return;
    };

    let point = document.rope().offset_to_point(view.selections.primary().head);
    let carets = view.selections.len();
    let mut parts = vec![format!("{}:{}", point.line + 1, point.column + 1)];

    if carets > 1 {
        parts.push(format!("{carets} carets"));
    }

    parts.extend(ide.vcs_branch_label().map(|branch| format!("\u{2442} {branch}")));
    parts.push(document.buffer().line_ending().as_str().replace("\r\n", "CRLF").replace('\n', "LF"));
    let encoding = document.encoding.name();
    let before_encoding = parts.join(GAP);
    parts.push(encoding.to_string());
    parts.push(ide.language_label());

    match &ide.focus {
        Focus::Tree => parts.push("focus: Project".to_string()),
        Focus::Panel(id) => parts.push(format!("focus: {}", Ide::panel_title(id))),
        Focus::Editor | Focus::Popup => {}
    }

    let text = parts.join(GAP);
    let x = right - painter.ui_width(&text);
    painter.ui_text(bar, x, &text, painter.theme.text_dim);
    painter.scene.node("status-position", &text, bar);

    // The encoding is a button: it chooses another one.
    let at = x + painter.ui_width(&format!("{before_encoding}{GAP}"));
    let cell = Rect::new(at - 6.0, bar.y, painter.ui_width(encoding) + 12.0, bar.h);
    painter.widget(cell, Target::Command("file.select_encoding".into()), "button", &format!("Encoding: {encoding}"));

    // The language of an SQL file is a button: it chooses the dialect.
    if document.lexical().is_some_and(|lexical| lexical.sql_dialect().is_some()) {
        let label = ide.language_label();
        let at = x + painter.ui_width(&text) - painter.ui_width(&label);
        let cell = Rect::new(at - 6.0, bar.y, painter.ui_width(&label) + 12.0, bar.h);
        painter.widget(cell, Target::Command("sql.select_dialect".into()), "button", &format!("SQL dialect: {label}"));
    }
}
