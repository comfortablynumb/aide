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
        (None, Some(config)) => format!("{}{}", config.name, ide.build_note(config)),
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
    let shown = shown.zip(ide.editors.active_view());
    let mut parts = shown.map(|(document, view)| caret_parts(document, view)).unwrap_or_default();
    parts.extend(branch_parts(ide));

    if let Some((document, _)) = shown {
        parts.extend(file_parts(document));
        let dialect = document.lexical().is_some_and(|lexical| lexical.sql_dialect().is_some());
        parts.push(StatusPart { button: dialect.then_some(("sql.select_dialect", "SQL dialect")), ..StatusPart::text(ide.language_label()) });
        parts.extend(focus_part(ide));
    }

    if !parts.is_empty() {
        paint_parts(painter, (bar, right), &parts);
    }
}

/// What has the keyboard, when that is not the file.
fn focus_part(ide: &Ide) -> Option<StatusPart> {
    match &ide.focus {
        Focus::Tree => Some(StatusPart::text("focus: Project".to_string())),
        Focus::Panel(id) => Some(StatusPart::text(format!("focus: {}", Ide::panel_title(id)))),
        Focus::Editor | Focus::Popup => None,
    }
}

/// Where the caret is, and how many there are.
fn caret_parts(document: &aide_editor::Document, view: &aide_editor::View) -> Vec<StatusPart> {
    let point = document.rope().offset_to_point(view.selections.primary().head);
    let carets = view.selections.len();
    let place = StatusPart::text(format!("{}:{}", point.line + 1, point.column + 1));
    std::iter::once(place).chain((carets > 1).then(|| StatusPart::text(format!("{carets} carets")))).collect()
}

/// The branch, and how its checks stand on GitHub.
fn branch_parts(ide: &Ide) -> Vec<StatusPart> {
    let branch = ide.vcs_branch_label().map(|branch| StatusPart::text(format!("\u{2442} {branch}")));
    let checks = ide.github_mark().map(|(state, text)| StatusPart {
        color: (state == aide_vcs::CiState::Failed).then_some(ide.theme.error),
        ..StatusPart::button(text.to_string(), "github.show", "Checks on GitHub")
    });
    branch.into_iter().chain(checks).collect()
}

/// A piece of the status bar; as a button it runs a command and says
/// what it is about.
struct StatusPart {
    text: String,
    button: Option<(&'static str, &'static str)>,
    /// Set for what is to be noticed.
    color: Option<aide_ui::Color>,
}

impl StatusPart {
    fn text(text: String) -> Self {
        Self { text, button: None, color: None }
    }

    fn button(text: String, command: &'static str, about: &'static str) -> Self {
        Self { text, button: Some((command, about)), color: None }
    }
}

/// How the file is indented and stored.
fn file_parts(document: &aide_editor::Document) -> [StatusPart; 3] {
    [
        StatusPart::button(document.settings.indent().label(), "file.select_indentation", "Indentation"),
        StatusPart::button(document.buffer().line_ending().name().to_string(), "file.select_line_ending", "Line endings"),
        StatusPart::button(document.encoding.name().to_string(), "file.select_encoding", "Encoding"),
    ]
}

fn paint_parts(painter: &mut Painter, (bar, right): (Rect, f32), parts: &[StatusPart]) {
    let text = parts.iter().map(|part| part.text.as_str()).collect::<Vec<_>>().join(GAP);
    let x = right - painter.ui_width(&text);
    painter.scene.node("status-position", &text, bar);
    let mut end = 0;

    for part in parts {
        end += part.text.len();
        let width = painter.ui_width(&part.text);
        let at = x + painter.ui_width(&text[..end]) - width;
        painter.ui_text(bar, at, &part.text, part.color.unwrap_or(painter.theme.text_dim));

        if let Some((command, about)) = part.button {
            let cell = Rect::new(at - 6.0, bar.y, width + 12.0, bar.h);
            painter.widget(cell, Target::Command(command.into()), "button", &format!("{about}: {}", part.text));
        }

        end += GAP.len();
    }
}
