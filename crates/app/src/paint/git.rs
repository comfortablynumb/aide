//! Paints the Git tool window: toolbar, the tree of changes with the
//! commit message under it, the commits, and the text on the right.

use super::icons::Icon;
use super::painter::Painter;
use super::text_field::{self, FieldLook};
use crate::fields::FieldId;
use crate::git::{GitPane, GitTab};
use crate::ide::{Focus, Ide};
use crate::panels::PanelLine;
use crate::target::Target;
use aide_ui::{Color, Rect};
use aide_vcs::{ChangeNode, ChangeRow, Check, FileState};

const PADDING: f32 = 10.0;
const INDENT: f32 = 16.0;
pub(super) const CHECK: f32 = 12.0;

/// A button that says what it does.
pub(super) struct TextButton {
    pub label: &'static str,
    pub command: &'static str,
    pub enabled: bool,
    /// Drawn as switched on.
    pub active: bool,
}

/// Paints `button` in `bar` at `x`; returns where the next one starts.
pub(super) fn paint_text_button(painter: &mut Painter, bar: Rect, x: f32, button: &TextButton) -> f32 {
    let width = painter.ui_width(button.label) + 16.0;
    let area = Rect::new(x, bar.y + 3.0, width, bar.h - 7.0).intersect(&bar);

    if button.active {
        painter.fill(area, painter.theme.selection);
    }

    painter.ui_text_centered(area, button.label, if button.enabled { painter.theme.text } else { painter.theme.gutter_text });
    painter.widget(area, Target::Command(button.command.into()), "button", button.label);
    x + width + 2.0
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let ui = &ide.vcs.ui;
    let rects = ui.rects;
    paint_toolbar(ide, painter, rects.toolbar);

    match ui.tab {
        GitTab::Output => paint_lines(ide, painter, rects.content, &ide.git_lines()),
        GitTab::Changes => {
            paint_tree(ide, painter, rects.list);
            paint_message(ide, painter);
            super::git_diff::paint(ide, painter);
        }
        GitTab::Log => {
            paint_commits(ide, painter, rects.list);
            paint_commit_header(ide, painter, rects.header);
            paint_lines(ide, painter, rects.content, &ui.log.lines);
        }
    }

    if ui.tab != GitTab::Output {
        painter.fill(Rect::new(rects.splitter.x + 2.0, rects.body.y, 1.0, rects.body.h), painter.theme.border);
        painter.scene.hit(rects.splitter, Target::GitSplitter);
    }
}

/// The tabs; returns where the buttons start.
fn paint_tabs(ide: &Ide, painter: &mut Painter, toolbar: Rect) -> f32 {
    let output = matches!(ide.vcs.view, crate::vcs::GitView::Text(_));
    let tabs = [(GitTab::Changes, "Changes", true), (GitTab::Log, "Log", true), (GitTab::Output, "Output", output)];
    let mut x = toolbar.x + PADDING;

    for (tab, title, _) in tabs.into_iter().filter(|(_, _, shown)| *shown) {
        let width = painter.ui_width(title);
        let active = ide.vcs.ui.tab == tab;
        painter.ui_text(toolbar, x, title, if active { painter.theme.text } else { painter.theme.text_dim });

        if active {
            painter.fill(Rect::new(x, toolbar.bottom() - 3.0, width, 2.0), painter.theme.accent);
        }

        painter.widget(Rect::new(x - 6.0, toolbar.y, width + 12.0, toolbar.h - 1.0), Target::GitTab(tab), "tab", title);
        x += width + 20.0;
    }

    x
}

fn paint_toolbar(ide: &Ide, painter: &mut Painter, toolbar: Rect) {
    let mut x = paint_tabs(ide, painter, toolbar);
    let in_repository = ide.vcs.root.is_some();
    let selected = ide.vcs.ui.selected.is_some() && ide.vcs.ui.tab == GitTab::Changes;
    let stopped = ide.vcs.operation.is_some();
    let branches: &[(&'static str, &'static str, bool)] = match stopped {
        true => &[("Continue", "vcs.continue", true), ("Abort", "vcs.abort_prompt", true)],
        false => &[("Merge", "vcs.merge_prompt", in_repository), ("Rebase", "vcs.rebase_prompt", in_repository)],
    };
    let groups: [&[(&'static str, &'static str, bool)]; 4] = [
        &[("Refresh", "vcs.refresh", true), ("Rollback", "vcs.rollback_prompt", selected)],
        &[("Stash", "vcs.stash_prompt", in_repository), ("Unstash", "vcs.unstash_prompt", in_repository)],
        branches,
        &[("Fetch", "vcs.fetch", in_repository), ("Pull", "vcs.pull", in_repository), ("Push", "vcs.push", in_repository)],
    ];

    for group in groups {
        painter.fill(Rect::new(x + 3.0, toolbar.y + 7.0, 1.0, toolbar.h - 14.0), painter.theme.separator);
        x += 9.0;

        for (label, command, enabled) in group {
            x = paint_text_button(painter, toolbar, x, &TextButton { label, command, enabled: *enabled, active: stopped && *label == "Continue" });
        }
    }

    paint_branch(ide, painter, toolbar, x);
    painter.fill(Rect::new(toolbar.x, toolbar.bottom() - 1.0, toolbar.w, 1.0), painter.theme.border);
}

/// The branch at the right end of the toolbar; a click switches branch.
fn paint_branch(ide: &Ide, painter: &mut Painter, toolbar: Rect, after: f32) {
    let Some(label) = ide.vcs_branch_label() else {
        return;
    };
    let width = painter.ui_width(&label) + 28.0;
    let area = Rect::new((toolbar.right() - width - PADDING).max(after + PADDING), toolbar.y + 3.0, width, toolbar.h - 7.0).intersect(&toolbar);
    painter.icon(Rect::new(area.x, area.y, 20.0, area.h), Icon::Branch, painter.theme.text_dim);
    painter.ui_text(area, area.x + 22.0, &label, painter.theme.text);
    painter.widget(area, Target::Command("vcs.checkout_prompt".into()), "button", &label);
}

fn empty_text(ide: &Ide) -> &'static str {
    match ide.vcs.root {
        Some(_) => "Nothing to commit: the files match the last commit",
        None => "This folder is not in a git repository",
    }
}

fn paint_tree(ide: &Ide, painter: &mut Painter, area: Rect) {
    let ui = &ide.vcs.ui;
    let row = painter.metrics.row;
    let rows = ide.git_rows();
    painter.scene.hit(area, Target::GitPane(GitPane::List));

    if rows.is_empty() {
        let place = Rect::new(area.x, area.y + 6.0, area.w, row).intersect(&area);
        return painter.ui_text(place, place.x + PADDING, empty_text(ide), painter.theme.text_dim);
    }

    let focused = ide.focus == Focus::Panel("git".into()) && ui.pane == GitPane::List && !ui.typing;
    let visible = crate::util::rows_in(area, row);

    for (slot, (index, line)) in rows.iter().enumerate().skip(ui.list_scroll).take(visible).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * row, area.w - 1.0, row).intersect(&area);

        if ui.selected.as_deref() == Some(line.key.as_str()) {
            painter.fill(place, if focused { painter.theme.selection } else { painter.theme.hover });
        }

        paint_tree_row(painter, place, (index, line));
    }
}

fn state_color(painter: &Painter, state: Option<FileState>) -> Color {
    match state {
        Some(FileState::Added) => painter.theme.success,
        Some(FileState::Deleted) => painter.theme.text_dim,
        Some(FileState::Untracked) => painter.theme.warning,
        Some(FileState::Conflicted) => painter.theme.error,
        Some(FileState::Modified | FileState::Renamed) => painter.theme.accent,
        Some(FileState::Unchanged) | None => painter.theme.text,
    }
}

/// A box that is empty, holds a bar (some files staged) or a tick.
pub(super) fn paint_check(painter: &mut Painter, place: Rect, check: Check) {
    let on = check != Check::Off;
    painter.fill(place, if on { painter.theme.accent } else { painter.theme.text_dim });

    match check {
        Check::Off => painter.fill(place.inset(1.0), painter.theme.panel_bg),
        Check::Mixed => painter.fill(Rect::new(place.x + 3.0, place.y + 5.0, place.w - 6.0, 2.0), Color::rgb(255, 255, 255)),
        Check::On => painter.icon(place, Icon::Check, Color::rgb(255, 255, 255)),
    }
}

fn paint_tree_row(painter: &mut Painter, place: Rect, (index, row): (usize, &ChangeRow)) {
    let x = place.x + 6.0 + row.depth as f32 * INDENT;
    let folder = row.node != ChangeNode::File;
    painter.widget(place, Target::GitRow(index), if folder { "folder" } else { "file" }, &row.key);

    if folder {
        let arrow = Rect::new(x - 2.0, place.y, INDENT, place.h).intersect(&place);
        let chevron = if row.expanded { super::icons::Icon::ChevronDown } else { super::icons::Icon::ChevronRight };
        painter.icon(Rect::new(x - 3.0, place.y, 16.0, place.h), chevron, painter.theme.text_dim);
        painter.scene.hit(arrow, Target::GitArrow(index));
    }

    let check = Rect::new(x + INDENT, place.y + ((place.h - CHECK) / 2.0).round(), CHECK, CHECK).intersect(&place);
    paint_check(painter, check, row.check);
    painter.widget(check.inset(-3.0).intersect(&place), Target::GitCheck(index), "checkbox", &row.key);
    let label_x = x + INDENT + CHECK + 8.0;
    painter.ui_text(place, label_x, &row.label, if folder { painter.theme.text } else { state_color(painter, row.state) });

    if folder {
        let count = if row.count == 1 { "1 file".to_string() } else { format!("{} files", row.count) };
        painter.ui_text(place, label_x + painter.ui_width(&row.label) + 10.0, &count, painter.theme.text_dim);
    }
}

/// The commit message field and the Commit button.
fn paint_message(ide: &Ide, painter: &mut Painter) {
    let ui = &ide.vcs.ui;
    let rects = ui.rects;
    painter.fill(Rect::new(rects.message.x, rects.message.y, rects.message.w + rects.commit.w, 1.0), painter.theme.border);
    let amend = painter.ui_width("Amend") + 18.0;
    let field = Rect::new(rects.message.x + 6.0, rects.message.y + 5.0, (rects.message.w - 10.0 - amend).max(0.0), rects.message.h - 9.0);
    painter.fill(field, painter.theme.editor_bg);
    let typing = ui.typing && ide.focus == Focus::Panel("git".into());
    painter.fill(Rect::new(field.x, field.bottom() - 1.0, field.w, 1.0), if typing { painter.theme.accent } else { painter.theme.border });
    let hint = "Commit message (Enter commits)";
    painter.scene.hit(rects.message, Target::GitMessage);
    let area = Rect::new(field.x + 8.0, field.y, field.w - 16.0, field.h);
    text_field::paint(painter, area, &ui.message, FieldLook { id: FieldId::CommitMessage, focused: typing, hint });
    painter.scene.node("git-message", if ui.message.is_empty() { hint } else { &ui.message }, rects.message);
    let bar = Rect::new(field.right() + 2.0, rects.message.y + 2.0, amend, rects.message.h - 2.0);
    paint_text_button(
        painter,
        bar,
        bar.x,
        &TextButton { label: "Amend", command: "vcs.toggle_amend", enabled: ide.vcs.root.is_some(), active: ui.amend.is_some() },
    );
    let button = Rect::new(rects.commit.x, rects.commit.y + 5.0, rects.commit.w - 6.0, rects.commit.h - 9.0);
    painter.fill(button, painter.theme.accent);
    painter.ui_text_centered(button, "Commit", Color::rgb(255, 255, 255));
    painter.widget(button, Target::Command("vcs.commit_typed".into()), "button", "Commit");
}

fn paint_commits(ide: &Ide, painter: &mut Painter, area: Rect) {
    let ui = &ide.vcs.ui;
    let row = painter.metrics.row;
    painter.scene.hit(area, Target::GitPane(GitPane::List));

    if ui.log.commits.is_empty() {
        let place = Rect::new(area.x, area.y + 6.0, area.w, row).intersect(&area);
        return painter.ui_text(place, place.x + PADDING, "No commits yet", painter.theme.text_dim);
    }

    let focused = ide.focus == Focus::Panel("git".into()) && ui.pane == GitPane::List;
    let visible = crate::util::rows_in(area, row);

    for (slot, (index, commit)) in ui.log.commits.iter().enumerate().skip(ui.list_scroll).take(visible).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * row, area.w - 1.0, row).intersect(&area);

        if ui.log.selected == index {
            painter.fill(place, if focused { painter.theme.selection } else { painter.theme.hover });
        }

        let detail = format!("{}  {}", commit.author, commit.date);
        let detail_x = (place.right() - painter.ui_width(&detail) - PADDING).max(place.x + 120.0);
        let subject = Rect::new(place.x, place.y, (detail_x - place.x - 8.0).max(0.0), place.h);
        painter.ui_text(subject, place.x + PADDING, &commit.subject, painter.theme.text);
        painter.ui_text(place, detail_x, &detail, painter.theme.text_dim);
        painter.widget(place, Target::GitCommitRow(index), "commit", &commit.hash);
    }
}

fn paint_commit_header(ide: &Ide, painter: &mut Painter, header: Rect) {
    let log = &ide.vcs.ui.log;
    let title = log.commits.get(log.selected).map(|commit| format!("{}  {}", commit.hash, commit.subject)).unwrap_or_default();
    painter.ui_text(header, header.x + PADDING, &title, painter.theme.text);
    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}

/// Lines of git output, coloured as a diff.
fn paint_lines(ide: &Ide, painter: &mut Painter, area: Rect, lines: &[PanelLine]) {
    let line_height = painter.metrics.line;
    painter.fill(area, painter.theme.editor_bg);
    painter.scene.hit(area, Target::GitPane(GitPane::Content));
    let visible = crate::util::rows_in(area, line_height) + 1;

    for (slot, line) in lines.iter().skip(ide.vcs.ui.content_scroll).take(visible).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * line_height, area.w, line_height).intersect(&area);
        super::panel::paint_line(painter, place, line);
    }
}
