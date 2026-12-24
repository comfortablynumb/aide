//! Paints the Profile page: the flame graph or the list of functions.

use super::git::{paint_text_button, TextButton};
use super::painter::Painter;
use crate::ide::Ide;
use crate::profile::{millis, placed, ProfileView, Profiled, FRAME};
use crate::target::Target;
use aide_ui::{Color, Rect};

const PADDING: f32 = 10.0;
/// A narrower function shows no name.
const NAMED: f32 = 28.0;
/// Colours of the functions of the project, and of all others; several
/// of each, so that neighbours can be told apart.
const OWN: [Color; 4] = [Color::rgb(222, 138, 74), Color::rgb(214, 120, 64), Color::rgb(229, 158, 88), Color::rgb(205, 128, 84)];
const OTHERS: [Color; 4] = [Color::rgb(125, 146, 176), Color::rgb(112, 134, 166), Color::rgb(139, 158, 186), Color::rgb(120, 150, 170)];
const NAME: Color = Color::rgb(24, 26, 30);
/// Columns of the list: the function itself, and with what it calls.
const COLUMN: f32 = 84.0;

fn color_of(profiled: &Profiled, function: usize) -> Color {
    let name = &profiled.profile.functions[function].name;
    let number = name.bytes().fold(7usize, |number, byte| number.wrapping_mul(31).wrapping_add(usize::from(byte)));

    if profiled.own[function] {
        OWN[number % OWN.len()]
    } else {
        OTHERS[number % OTHERS.len()]
    }
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let page = &ide.profile.page;
    let Some(profiled) = &page.profiled else {
        return;
    };
    paint_header(painter, page.rects.header, (profiled, page.view));
    let body = page.rects.body;
    painter.fill(body, painter.theme.editor_bg);
    painter.scene.hit(body, Target::ProfilePage);
    painter.scene.node("profile", &profiled.name, body);

    match page.view {
        ProfileView::Flame => paint_flame(painter, body, profiled),
        ProfileView::Functions => paint_functions(painter, body, profiled),
    }
}

fn paint_header(painter: &mut Painter, header: Rect, (profiled, view): (&Profiled, ProfileView)) {
    painter.fill(header, painter.theme.panel_bg);
    let mut x = header.x + PADDING;

    for (label, color) in [("Project", OWN[0]), ("Libraries", OTHERS[0])] {
        painter.fill(Rect::new(x, header.y + (header.h - 10.0) / 2.0, 10.0, 10.0), color);
        painter.ui_text(header, x + 16.0, label, painter.theme.text_dim);
        x += 16.0 + painter.ui_width(label) + 14.0;
    }

    let time = format!("{} of processor time", millis(profiled.profile.total()));
    painter.ui_text(header, x, &time, painter.theme.text_dim);
    x += painter.ui_width(&time) + 10.0;
    let flame = view == ProfileView::Flame;
    let buttons = [
        TextButton { label: "Flame Graph", command: "profile.show_flame_graph", enabled: true, active: flame },
        TextButton { label: "Functions", command: "profile.show_functions", enabled: true, active: !flame },
        TextButton { label: "Zoom Out", command: "profile.zoom_out", enabled: flame && profiled.zoom != 0, active: false },
        TextButton { label: "Source", command: "profile.open_source", enabled: true, active: false },
        TextButton { label: "Run Again", command: "profile.again", enabled: true, active: false },
        TextButton { label: "Close", command: "profile.close", enabled: true, active: false },
    ];
    let width: f32 = buttons.iter().map(|button| painter.ui_width(button.label) + 18.0).sum();
    let mut at = (header.right() - width - 4.0).max(x);

    for button in &buttons {
        at = paint_text_button(painter, header, at, button);
    }
}

fn paint_flame(painter: &mut Painter, body: Rect, profiled: &Profiled) {
    let zoom_level = profiled.profile.path(profiled.zoom).len() - 1;
    let selected = profiled.profile.nodes[profiled.selected].function;

    for place in placed(&profiled.profile, profiled.zoom, body.w) {
        let y = body.y + (place.level as f32 - profiled.level as f32) * FRAME;
        // A line of the background keeps neighbours apart.
        let whole = Rect::new(body.x + place.x, y, (place.width - 1.0).max(1.0), FRAME - 1.0);
        let shown = whole.intersect(&body);

        if shown.is_empty() {
            continue;
        }

        let function = profiled.profile.nodes[place.node].function;
        let caller = place.level < zoom_level;
        painter.fill(shown, if caller { painter.theme.hover } else { color_of(profiled, function) });
        let target = Target::ProfileFrame(place.node);

        if place.width < NAMED {
            painter.highlight(shown, &target);
            painter.scene.hit(shown, target);
            continue;
        }

        let name = &profiled.profile.functions[function].name;
        let text = Rect::new(shown.x, shown.y, shown.w - 3.0, shown.h);
        painter.ui_text(text, whole.x + 5.0, name, if caller { painter.theme.text_dim } else { NAME });
        painter.widget(shown, target, "frame", name);

        // The selected function, wherever it is called.
        if place.node == profiled.selected || (function == selected && !caller) {
            painter.scene.frame(shown, painter.theme.text);
        }
    }
}

fn paint_functions(painter: &mut Painter, body: Rect, profiled: &Profiled) {
    let row_height = painter.metrics.row;
    let mut rest = body;
    let heading = rest.take_top(row_height);
    let columns = [(heading.x + PADDING, "Itself"), (heading.x + PADDING + COLUMN * 2.0, "With calls"), (heading.x + PADDING + COLUMN * 4.0, "Function")];

    for (x, label) in columns {
        painter.ui_text(heading, x, label, painter.theme.text_dim);
    }

    for (at, hot) in profiled.hot.iter().enumerate().skip(profiled.scroll) {
        let row = rest.take_top(row_height);

        if row.h < row_height {
            break;
        }

        if at == profiled.row {
            painter.fill(row, painter.theme.selection);
        }

        let function = &profiled.profile.functions[hot.function];
        let times = [hot.own, hot.total].map(|time| [millis(time), format!("{:.1}%", profiled.percent(time))]).concat();

        for (column, text) in times.iter().enumerate() {
            let color = if column % 2 == 0 { painter.theme.text } else { painter.theme.text_dim };
            painter.ui_text(row, row.x + PADDING + COLUMN * column as f32, text, color);
        }

        let x = columns[2].0;
        painter.fill(Rect::new(x, row.y + (row.h - 10.0) / 2.0, 10.0, 10.0).intersect(&row), color_of(profiled, hot.function));
        painter.ui_text(row, x + 16.0, &function.name, painter.theme.text);
        let place = function
            .file
            .as_deref()
            .map(|file| format!("{}{}", aide_workspace::file_name_of(file), function.line.map(|line| format!(":{line}")).unwrap_or_default()));
        painter.ui_text(row, x + 16.0 + painter.ui_width(&function.name) + 12.0, &place.unwrap_or_default(), painter.theme.text_dim);
        painter.widget(row, Target::ProfileRow(at), "function", &function.name);
    }
}
