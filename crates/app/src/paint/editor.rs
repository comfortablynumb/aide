use super::gutter;
use super::painter::Painter;
use super::TAB_BAR_HEIGHT;
use crate::hints::{hints_between, Hint, HintedLine};
use crate::ide::{Focus, Ide};
use crate::metrics::Metrics;
use crate::semantic::CellRange;
use crate::target::Target;
use aide_editor::{display_line_prefix, Document, LineRows, StyledRun, View};
use aide_text::{Rope, RopeExt};
use aide_ui::{Color, Point, Rect, TextSpan};
use std::ops::Range;

pub(crate) const SCROLLBAR_WIDTH: f32 = 12.0;
pub(super) const GUTTER_PADDING: f32 = 28.0;

/// Width of the gutter for a buffer with `lines` lines.
/// Lines with more characters than this are drawn from their visible
/// part alone when they have no tabs.
const LONG_LINE: usize = 10_000;

pub(crate) fn gutter_width(lines: usize, metrics: &Metrics) -> f32 {
    let digits = lines.max(1).to_string().len().max(3);
    (digits as f32 + 1.0) * metrics.cell + GUTTER_PADDING + gutter::FOLD_WIDTH
}

/// A line on screen: where its first row is, counted from the top of the
/// view (above it when the line began earlier), and how it is wrapped.
struct ShownLine {
    line: usize,
    first_row: isize,
    rows: LineRows,
}

/// Everything the editor paint steps share.
pub(super) struct EditorFrame<'a> {
    pub doc: crate::tabs::DocId,
    pub document: &'a Document,
    pub view: &'a View,
    pub area: Rect,
    pub text: Rect,
    pub focused: bool,
    /// The pane with keyboard focus; only it takes clicks on text and gutter.
    pub primary: bool,
    /// The lines on screen, without the folded ones.
    shown: Vec<ShownLine>,
    /// Inlay hints of the document, sorted by offset.
    hints: &'a [Hint],
}

/// The lines `view` shows, from the top.
fn shown_lines(document: &Document, view: &View) -> Vec<ShownLine> {
    let rope = document.rope();
    let mut row = -(view.scroll_row as isize);
    let place = |line| {
        let rows = view.rows_of(rope, line);
        let first_row = row;
        row += rows.count() as isize;
        ShownLine { line, first_row, rows }
    };
    view.lines_in_view(rope).map(place).collect()
}

impl<'a> EditorFrame<'a> {
    /// The pane with keyboard focus.
    pub fn active(ide: &'a Ide) -> Option<Self> {
        let (document, view) = ide.editors.active_document().zip(ide.editors.active_view())?;
        Some(Self {
            doc: ide.editors.tabs[ide.editors.active?].doc,
            document,
            view,
            area: ide.geometry.editor_area,
            text: ide.geometry.editor_text,
            focused: ide.focus == Focus::Editor,
            primary: true,
            shown: shown_lines(document, view),
            hints: ide.hints_of(document),
        })
    }

    /// The pane beside it, when the editor is split.
    fn other(ide: &'a Ide) -> Option<Self> {
        let (split, pane) = ide.editors.split.zip(ide.geometry.other)?;
        let (document, tab) = ide.editors.document(split.other).zip(ide.editors.tabs.get(split.other))?;
        let (view, shown) = (&tab.view, shown_lines(document, &tab.view));
        Some(Self { doc: tab.doc, document, view, area: pane.area, text: pane.text, focused: false, primary: false, shown, hints: ide.hints_of(document) })
    }

    pub fn tab_width(&self) -> usize {
        self.document.settings.indent_width.max(1)
    }

    /// The lines on screen, without the folded ones.
    pub fn lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.shown.iter().map(|shown| shown.line)
    }

    fn shown(&self, line: usize) -> Option<&ShownLine> {
        self.shown.binary_search_by_key(&line, |shown| shown.line).ok().map(|index| &self.shown[index])
    }

    pub fn is_visible(&self, line: usize) -> bool {
        self.shown(line).is_some()
    }

    fn row_y(&self, row: isize, metrics: &Metrics) -> f32 {
        self.text.y + row as f32 * metrics.line
    }

    /// The top of the first row of a line; above the text when only its
    /// later rows are in view.
    pub fn line_y(&self, line: usize, metrics: &Metrics) -> f32 {
        self.row_y(self.shown(line).map_or(0, |shown| shown.first_row), metrics)
    }

    /// The height of all rows of a line.
    pub fn line_height(&self, line: usize, metrics: &Metrics) -> f32 {
        self.shown(line).map_or(1, |shown| shown.rows.count()) as f32 * metrics.line
    }

    /// The top left corner of the character at `column` of `line`.
    pub fn place(&self, line: usize, column: usize, metrics: &Metrics) -> Point {
        let Some(shown) = self.shown(line) else {
            return Point::new(self.text.x, self.text.y);
        };
        let index = shown.rows.row_of_column(column);
        let row = shown.rows.row(index);
        let cell = (self.cell_of(shown, column) + row.indent) as f32 - (row.cells.start + self.view.scroll_column) as f32;
        Point::new(self.text.x + cell * metrics.cell, self.row_y(shown.first_row + index as isize, metrics))
    }

    /// The cell of the line at which `column` is drawn, tabs and hints
    /// counted.
    fn cell_of(&self, shown: &ShownLine, column: usize) -> usize {
        let point = aide_text::Point::new(shown.line, column);

        if shown.rows.is_wrapped() {
            return self.view.cell_of(self.document.rope(), point);
        }

        if self.is_plain(shown.line, column) {
            return column;
        }

        self.hinted(shown.line, &self.document.rope().line_prefix(shown.line, column)).cell(column)
    }

    /// The rectangles that the characters `columns` of `line` take, one
    /// on each row, cut to the text area.
    pub fn spans(&self, line: usize, columns: Range<usize>, metrics: &Metrics) -> Vec<Rect> {
        let Some(shown) = self.shown(line) else {
            return Vec::new();
        };
        let (first, last) = (shown.rows.row_of_column(columns.start), shown.rows.row_of_column(columns.end));
        let from = self.place(line, columns.start, metrics);
        let span = |index: usize| {
            let row = shown.rows.row(index);
            let left = if index == first { from.x } else { self.text.x + row.indent as f32 * metrics.cell };
            let right = match index == last {
                true => self.place(line, columns.end, metrics).x,
                false => self.text.x + (row.indent + row.cells.len()) as f32 * metrics.cell,
            };
            Rect::new(left, self.row_y(shown.first_row + index as isize, metrics), right - left, metrics.line).intersect(&self.text)
        };
        (first..=last).filter(|index| self.sees(shown, *index)).map(span).collect()
    }

    /// Whether row `index` of a line is in view.
    fn sees(&self, shown: &ShownLine, index: usize) -> bool {
        (0..=self.view.visible_lines as isize).contains(&(shown.first_row + index as isize))
    }

    /// Where notes after the text of a line begin.
    pub fn after_text(&self, line: usize, metrics: &Metrics) -> Point {
        let end = self.document.rope().line_text(line).trim_end().chars().count();
        let folded = if self.view.folds.at(line).is_some() { gutter::FOLDED_CELLS } else { 0 };
        let at = self.place(line, end, metrics);
        Point::new(at.x + (3 + folded) as f32 * metrics.cell, at.y)
    }

    /// Whether the first `chars` characters of a very long line each take
    /// exactly one cell (no tabs, no hints). Such a line is drawn from the
    /// part in view alone, without walking the megabytes before it.
    fn is_plain(&self, line: usize, chars: usize) -> bool {
        let rope = self.document.rope();
        self.hints.is_empty() && rope.line_len(line) > LONG_LINE && !rope.line_has_tab(line, chars)
    }

    fn hinted<'b>(&'b self, line: usize, text: &'b str) -> HintedLine<'b> {
        let start = self.document.rope().line_start(line);
        let hints = hints_between(self.hints, start, start + text.chars().count());
        let (rope, tab_width) = (self.document.rope(), self.tab_width());
        let hints = if hints.is_empty() || crate::hints::has_room(self.view, rope, line, hints) { hints } else { &[] };
        HintedLine { text, start, hints, tab_width }
    }

    /// How many characters of a line can reach the screen: a cell shows
    /// at most one, so no more than the cells up to the right edge.
    pub fn shown_chars(&self, line: usize) -> usize {
        match self.shown(line).filter(|shown| shown.rows.is_wrapped()) {
            Some(shown) => shown.rows.row((self.view.visible_lines as isize - shown.first_row).max(0) as usize).chars.end,
            None => self.view.scroll_column + self.view.visible_columns + 2,
        }
    }

    /// The parts of a line to draw: where each is drawn, and which of the
    /// cells of the line it shows.
    fn drawn(&self, line: usize, metrics: &Metrics) -> Vec<(Point, Range<usize>)> {
        let Some(shown) = self.shown(line) else {
            return Vec::new();
        };

        if !shown.rows.is_wrapped() {
            let from = self.view.scroll_column;
            return vec![(Point::new(self.text.x, self.line_y(line, metrics)), from..from + self.view.visible_columns + 2)];
        }

        let first = (-shown.first_row).max(0) as usize;
        let last = shown.rows.count().min((self.view.visible_lines as isize + 1 - shown.first_row).max(0) as usize);
        let part = |index: usize| {
            let row = shown.rows.row(index);
            (Point::new(self.text.x + row.indent as f32 * metrics.cell, self.row_y(shown.first_row + index as isize, metrics)), row.cells)
        };
        (first..last).map(part).collect()
    }

    /// Draws the cells of a line, coloured in pieces, on its rows.
    pub fn paint_cells(&self, painter: &mut Painter, line: usize, pieces: &[TextSpan]) {
        for (at, cells) in self.drawn(line, &painter.metrics) {
            let spans = cut_pieces(pieces, cells);

            if spans.iter().any(|span| !span.text.trim().is_empty()) {
                painter.code_line(at, self.text, spans);
            }
        }
    }
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let mut center = ide.geometry.dock.center;
    center.take_top(TAB_BAR_HEIGHT);
    painter.fill(center, painter.theme.editor_bg);
    let Some(frame) = EditorFrame::active(ide) else {
        super::welcome::paint(ide, painter, center);
        return;
    };

    if ide.markdown_previewed().is_none() {
        paint_frame(ide, &frame, painter);
    }

    super::markdown::paint(ide, painter);
    super::markdown::paint_switch(ide, painter, ide.geometry.markdown.unwrap_or(frame.area));
    paint_other_pane(ide, painter);
}

/// Paints one editor pane.
fn paint_frame(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    if let Some(view) = ide.editors.pictures.of(frame.doc) {
        return super::pictures::paint(painter, frame.area, (view, frame.primary));
    }

    paint_rulers(frame, painter);
    super::conflicts::paint_tints(ide, frame, painter);
    paint_current_line(frame, painter);
    paint_execution_point(ide, frame, painter);
    gutter::paint_guides(frame, painter);
    super::highlights::paint(ide, frame, painter);
    paint_selections(frame, painter);
    paint_lines(ide, frame, painter);
    let problems = frame.document.path.as_deref().map(|path| ide.problems_in(path)).unwrap_or_default();
    let found = ide.find.marks.as_ref().filter(|_| frame.primary).map_or(&[][..], |marks| &marks.lines);
    paint_problems(&problems, frame, painter);
    paint_carets(frame, painter);
    super::scrollbar::paint(frame, painter, (&problems, found));
    let name = frame.document.path.as_deref().unwrap_or("untitled");

    if frame.primary {
        paint_run_markers(ide, frame, painter);
        painter.scene.hit(frame.text, Target::EditorText);
        gutter::paint_folded(frame, painter);
        super::conflicts::paint_buttons(ide, frame, painter);
        paint_lenses(ide, frame, painter);
        paint_inline_values(ide, frame, painter);
        let track = Rect::new(frame.area.right() - SCROLLBAR_WIDTH, frame.area.y, SCROLLBAR_WIDTH, frame.area.h);
        painter.scene.hit(track, Target::Scrollbar);
        paint_minimap(ide, painter);
    }

    let outlines = &ide.editors.outlines;
    super::outline::paint_pinned(if frame.primary { &outlines.active } else { &outlines.other }, frame, painter);

    painter.scene.node(if frame.primary { "editor" } else { "editor-split" }, name, frame.text);
}

/// Paints the pane without keyboard focus; a click anywhere in it moves the
/// focus there.
fn paint_other_pane(ide: &Ide, painter: &mut Painter) {
    let Some(((split, pane), frame)) = ide.editors.split.zip(ide.geometry.other).zip(EditorFrame::other(ide)) else {
        return;
    };
    paint_frame(ide, &frame, painter);
    let divider = if split.active_on_right { pane.area.right() } else { pane.area.x - 1.0 };
    painter.fill(Rect::new(divider, pane.area.y, 1.0, pane.area.h), painter.theme.border);
    painter.scene.hit(pane.area, Target::OtherPane);
}

fn paint_rulers(frame: &EditorFrame, painter: &mut Painter) {
    for ruler in &frame.document.settings.rulers {
        let x = frame.text.x + (*ruler as f32 - frame.view.scroll_column as f32) * painter.metrics.cell;

        if x > frame.text.x {
            painter.fill(Rect::new(x, frame.text.y, 1.0, frame.text.h).intersect(&frame.text), painter.theme.ruler);
        }
    }
}

fn paint_current_line(frame: &EditorFrame, painter: &mut Painter) {
    let primary = frame.view.selections.primary();
    let line = frame.document.rope().offset_to_point(primary.head).line;

    if frame.view.selections.len() == 1 && primary.is_empty() && frame.is_visible(line) {
        let y = frame.line_y(line, &painter.metrics);
        let height = frame.line_height(line, &painter.metrics);
        painter.fill(Rect::new(frame.area.x, y, frame.area.w, height).intersect(&frame.area), painter.theme.line_highlight);
    }
}

/// The columns of a line that a selection covers, and whether it goes on
/// in the next line.
pub(super) struct SelectedPart {
    pub columns: Range<usize>,
    pub goes_on: bool,
}

/// The part of `line` that the selection from `start` to `end` covers.
pub(super) fn selected_part(rope: &Rope, (start, end): (aide_text::Point, aide_text::Point), line: usize) -> Option<SelectedPart> {
    let part = || {
        let from = if line == start.line { start.column } else { 0 };
        let to = if line == end.line { end.column } else { rope.line_len(line) };
        SelectedPart { columns: from..to, goes_on: line < end.line }
    };
    (start.line..=end.line).contains(&line).then(part)
}

/// Where each selection that holds text starts and ends.
pub(super) fn selected_ranges<'a>(frame: &'a EditorFrame) -> impl Iterator<Item = (aide_text::Point, aide_text::Point)> + 'a {
    let rope = frame.document.rope();
    let filled = frame.view.selections.items().iter().filter(|selection| !selection.is_empty());
    filled.map(|selection| (rope.offset_to_point(selection.start()), rope.offset_to_point(selection.end())))
}

fn paint_selections(frame: &EditorFrame, painter: &mut Painter) {
    let rope = frame.document.rope();
    let metrics = painter.metrics;

    for range in selected_ranges(frame) {
        for (line, part) in frame.lines().filter_map(|line| Some((line, selected_part(rope, range, line)?))) {
            let mut spans = frame.spans(line, part.columns, &metrics);

            // The line break is selected too.
            if let Some(last) = spans.last_mut().filter(|_| part.goes_on) {
                *last = Rect::new(last.x, last.y, last.w + metrics.cell, last.h).intersect(&frame.text);
            }

            for span in spans {
                painter.fill(span, painter.theme.selection);
            }
        }
    }
}

/// Where a line number begins in the gutter that ends at `right`.
pub(super) fn number_x(right: f32, number: &str, metrics: &Metrics) -> f32 {
    right - GUTTER_PADDING / 2.0 - gutter::FOLD_WIDTH - number.len() as f32 * metrics.cell
}

fn paint_lines(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let metrics = painter.metrics;
    let caret_line = frame.document.rope().offset_to_point(frame.view.selections.primary().head).line;
    let gutter = Rect::new(frame.area.x, frame.area.y, frame.text.x - frame.area.x, frame.area.h);

    let coverage = ide.line_coverage(frame.document.path.as_ref());
    let marks = frame.document.path.as_ref().and_then(|path| ide.vcs.marks.get(path)).map(Vec::as_slice).unwrap_or_default();

    for line in frame.lines() {
        let y = frame.line_y(line, &metrics);
        let row = Rect::new(gutter.x, y, gutter.w, metrics.line).intersect(&gutter);
        let rows = Rect::new(gutter.x, y, gutter.w, frame.line_height(line, &metrics)).intersect(&gutter);
        let number = (line + 1).to_string();
        let bright = line == caret_line || gutter::is_bookmarked(ide, frame, line);
        let color = if bright { painter.theme.text } else { painter.theme.gutter_text };
        let x = number_x(gutter.right(), &number, &metrics);

        gutter::paint_bookmark(ide, frame, painter, (line, rows));

        if !paint_breakpoint(ide, frame, painter, line) && frame.document.settings.line_numbers {
            painter.code_line(Point::new(x, y), row, vec![TextSpan { text: number, color }]);
        }

        paint_change_mark(marks, line + 1, rows, painter);
        paint_coverage_mark(coverage.and_then(|lines| lines.get(&(line + 1))), rows, painter);

        if frame.primary {
            painter.scene.hit(rows, Target::Gutter(line));
        }

        if frame.primary && marks.iter().any(|mark| mark.line == line + 1) {
            painter.scene.hit(Rect::new(rows.right() - GUTTER_PADDING / 2.0, rows.y, GUTTER_PADDING / 2.0, rows.h), Target::ChangeMark(line));
        }

        gutter::paint_fold_arrow(frame, painter, (line, row));

        paint_line_text(ide, frame, painter, line);
    }
}

/// Draws the text of one line: coloured by syntax and the language
/// server, with inlay hints, cut to the columns in view.
fn paint_line_text(ide: &Ide, frame: &EditorFrame, painter: &mut Painter, line: usize) {
    let rope = frame.document.rope();
    let chars = frame.shown_chars(line);

    if rope.line_len(line) > LONG_LINE && (frame.view.wrap.is_some() || frame.is_plain(line, chars)) {
        // Like other editors, lines this long are shown without colours.
        for (at, cells) in frame.drawn(line, &painter.metrics) {
            let text = rope.line_window(line, cells.start, cells.len()).replace('\t', " ");
            painter.code_line(at, frame.text, vec![TextSpan { text, color: painter.theme.text }]);
        }

        return;
    }

    let text = rope.line_prefix(line, chars);
    let cells = ide.line_token_cells(frame.document, line);
    let shown = display_line_prefix(frame.document, line, chars);
    let colored = recolor(line_pieces(&shown.runs, painter), &cells, painter);
    let hinted = frame.hinted(line, &text);
    let pieces = with_hints(colored, &hinted.inserts(), painter.theme.gutter_text);
    gutter::paint_whitespace(frame, painter, (line, &text), &hinted.inserts());
    frame.paint_cells(painter, line, &pieces);
}

/// Draws the usage counts after the lines that declare functions.
fn paint_lenses(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let rope = frame.document.rope();
    let metrics = painter.metrics;

    for lens in ide.lenses_of(frame.document) {
        let line = rope.offset_to_point(lens.offset.min(rope.len_chars())).line;

        if !frame.is_visible(line) {
            continue;
        }

        let Point { x, y } = frame.after_text(line, &metrics);
        let area = Rect::new(x, y, lens.label.chars().count() as f32 * metrics.cell, metrics.line).intersect(&frame.text);
        painter.code_line(Point::new(x, y), frame.text, vec![TextSpan { text: lens.label.clone(), color: painter.theme.gutter_text }]);
        painter.widget(area, Target::Lens(lens.offset), "code-lens", &lens.label);
    }
}

/// Draws the values of the paused frame's variables after their lines,
/// right of a usage count if the line has one.
fn paint_inline_values(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let rope = frame.document.rope();
    let metrics = painter.metrics;
    let path = frame.document.path.as_deref();

    for line in frame.lines() {
        let Some(text) = ide.inline_value(path, line) else {
            continue;
        };
        let lens = ide.lenses_of(frame.document).iter().find(|lens| rope.offset_to_point(lens.offset.min(rope.len_chars())).line == line);
        let after_lens = lens.map_or(0, |lens| lens.label.chars().count() + 3);
        let end = frame.after_text(line, &metrics);
        let (x, y) = (end.x + after_lens as f32 * metrics.cell, end.y);
        painter.code_line(Point::new(x, y), frame.text, vec![TextSpan { text: text.to_string(), color: painter.theme.syntax_color("comment") }]);
        let area = Rect::new(x, y, text.chars().count() as f32 * metrics.cell, metrics.line).intersect(&frame.text);
        painter.scene.node("inline-value", text, area);
    }
}

/// Draws a bar at the left edge of the gutter: green for a line the tests
/// ran, red for one they missed.
fn paint_coverage_mark(hits: Option<&u64>, row: Rect, painter: &mut Painter) {
    let Some(hits) = hits else {
        return;
    };
    let color = if *hits > 0 { painter.theme.success } else { painter.theme.error };
    let bar = Rect::new(row.x + 2.0, row.y, 4.0, row.h);
    painter.fill(bar.intersect(&row), color);
    painter.scene.node("coverage-mark", if *hits > 0 { "covered" } else { "missed" }, bar);
}

/// Draws the version control stripe of a line: green for added, blue for
/// modified, and a red notch where lines were deleted below.
fn paint_change_mark(marks: &[aide_vcs::LineMark], line: usize, row: Rect, painter: &mut Painter) {
    let Some(mark) = marks.iter().find(|mark| mark.line == line) else {
        return;
    };
    let (color, rect) = match mark.kind {
        aide_vcs::MarkKind::Added => (painter.theme.success, Rect::new(row.right() - 3.0, row.y, 3.0, row.h)),
        aide_vcs::MarkKind::Modified => (painter.theme.accent, Rect::new(row.right() - 3.0, row.y, 3.0, row.h)),
        aide_vcs::MarkKind::Deleted => (painter.theme.error, Rect::new(row.right() - 6.0, row.bottom() - 2.0, 6.0, 3.0)),
    };
    painter.fill(rect.intersect(&row), color);
    painter.scene.node("change-mark", &format!("{:?} line {line}", mark.kind), rect);
}

/// Height of the run marker's triangle, which breakpoints match.
const RUN_MARKER: f32 = 11.0;

/// Draws the breakpoint of `line` in place of its number: a filled dot, or
/// a hollow one when the debugger could not place it.
fn paint_breakpoint(ide: &Ide, frame: &EditorFrame, painter: &mut Painter, line: usize) -> bool {
    let Some(path) = frame.document.path.as_deref() else {
        return false;
    };
    let Some(breakpoint) = ide.debug.breakpoint_at(path, line + 1) else {
        return false;
    };
    let (y, height) = (frame.line_y(line, &painter.metrics), painter.metrics.line);

    if y < frame.area.y || y + height > frame.area.bottom() {
        // A marker cut off by the editor's edge is not drawn.
        return true;
    }

    let color = match (ide.debug.muted, breakpoint.is_special()) {
        (true, _) => painter.theme.gutter_text,
        (false, true) => painter.theme.warning,
        (false, false) => painter.theme.error,
    };
    // As large as the green run marker of the gutter.
    let radius = RUN_MARKER / 2.0;
    let center = Point::new(frame.text.x - GUTTER_PADDING / 2.0 - gutter::FOLD_WIDTH - radius - 1.0, y + height / 2.0);
    // The line itself is tinted, so the breakpoint shows at a glance.
    let rows = Rect::new(frame.text.x, y, frame.area.right() - frame.text.x, frame.line_height(line, &painter.metrics));
    painter.fill(rows.intersect(&frame.area), Color::rgba(color.r, color.g, color.b, 24));
    painter.disc(center, radius, color);

    if !ide.debug.is_verified(path, line + 1) {
        // Hollow while the debugger has not placed it.
        painter.disc(center, radius - 2.0, painter.theme.editor_bg);
    }

    let dot = Rect::new(center.x - radius, y, radius * 2.0, height);
    painter.scene.node("breakpoint", &format!("Breakpoint at line {}", line + 1), dot);
    true
}

/// Highlights the line where the selected stack frame is paused.
fn paint_execution_point(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let Some(point) = ide.debug.execution_point().filter(|point| frame.document.path.as_deref() == Some(point.path.as_str())) else {
        return;
    };
    let line = point.line.saturating_sub(1);

    if frame.is_visible(line) {
        let y = frame.line_y(line, &painter.metrics);
        let row = Rect::new(frame.area.x, y, frame.area.w, frame.line_height(line, &painter.metrics)).intersect(&frame.area);
        painter.fill(row, painter.theme.accent.with_alpha(70));
        painter.scene.node("execution-point", &format!("Paused at line {}", point.line), row);
    }
}

/// A green triangle in the gutter next to every `main` and test function.
fn paint_run_markers(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    for (index, entry) in ide.entries.items.iter().enumerate().filter(|(_, entry)| frame.is_visible(entry.line)) {
        let y = frame.line_y(entry.line, &painter.metrics);
        let marker = Rect::new(frame.area.x + 2.0, y, 18.0, painter.metrics.line).intersect(&frame.area);

        if marker.h <= 0.0 {
            // The line began above the view.
            continue;
        }

        painter.ui_text_centered(marker, "\u{25B6}", painter.theme.success);
        painter.widget(marker, Target::GutterRun(index), "run-marker", &format!("Run {}", entry.name));
    }
}

/// The columns a problem underlines: the word it is about, or the text of
/// the line when it only names that, as a failed test does.
fn underlined(rope: &Rope, problem: &aide_runner::Problem) -> Range<usize> {
    let line = problem.line - 1;
    let (begin, text) = (rope.line_start(line), aide_text::movement::first_non_blank(rope, line));

    let marked = if problem.column <= 1 && text > begin {
        text..rope.line_end(line)
    } else {
        aide_text::movement::word_range_at(rope, rope.point_to_offset(aide_text::Point::new(line, problem.column.saturating_sub(1))))
    };
    let start = rope.offset_to_point(marked.start).column;
    start..start + marked.len().max(1)
}

/// Underlines what every problem of this file is about and marks its line.
fn paint_problems(problems: &[aide_runner::Problem], frame: &EditorFrame, painter: &mut Painter) {
    let rope = frame.document.rope();
    let metrics = painter.metrics;

    for problem in problems.iter().filter(|problem| frame.is_visible(problem.line.saturating_sub(1))) {
        let line = problem.line - 1;
        let color = match problem.severity {
            aide_runner::Severity::Error => painter.theme.error,
            aide_runner::Severity::Warning => painter.theme.warning,
            _ => painter.theme.info,
        };
        let mark = Rect::new(frame.text.x - 8.0, frame.line_y(line, &metrics) + 3.0, 3.0, metrics.line - 6.0);
        painter.fill(mark.intersect(&frame.area), color);

        for span in frame.spans(line, underlined(rope, problem), &metrics) {
            painter.fill(Rect::new(span.x, span.y + metrics.line - 3.0, span.w, 2.0).intersect(&frame.text), color);
            painter.scene.node("problem", &format!("{}:{} {}", problem.line, problem.column, problem.message), span);
        }
    }
}

/// Keeps only the cells that are horizontally visible, so very long lines
/// cost no more to shape than short ones.
pub(super) fn line_pieces(runs: &[StyledRun], painter: &Painter) -> Vec<TextSpan> {
    runs.iter().map(|run| TextSpan { text: run.text.clone(), color: painter.theme.syntax_color(&run.scope) }).collect()
}

/// Gives the cells of each range the colour of its scope.
fn recolor(pieces: Vec<TextSpan>, ranges: &[CellRange], painter: &Painter) -> Vec<TextSpan> {
    if ranges.is_empty() {
        return pieces;
    }

    let mut result = Vec::with_capacity(pieces.len() + ranges.len() * 2);
    let mut cell = 0;

    for piece in pieces {
        let chars: Vec<char> = piece.text.chars().collect();
        let end = cell + chars.len();
        let mut at = cell;

        for range in ranges.iter().filter(|range| range.start < end && range.end > cell) {
            let (from, to) = (range.start.max(at), range.end.min(end));
            result.push(TextSpan { text: chars[at - cell..from - cell].iter().collect(), color: piece.color });
            result.push(TextSpan { text: chars[from - cell..to - cell].iter().collect(), color: painter.theme.syntax_color(range.scope) });
            at = to;
        }

        result.push(TextSpan { text: chars[at - cell..].iter().collect(), color: piece.color });
        cell = end;
    }

    result.retain(|span| !span.text.is_empty());
    result
}

/// Puts hint labels into a line at the given cells (counted before any
/// hint is inserted), splitting the piece they fall into.
pub(super) fn with_hints(pieces: Vec<TextSpan>, inserts: &[(usize, &str)], color: aide_ui::Color) -> Vec<TextSpan> {
    if inserts.is_empty() {
        return pieces;
    }

    let mut result = Vec::with_capacity(pieces.len() + inserts.len() * 2);
    let mut waiting = inserts.iter().peekable();
    let mut cell = 0;

    for piece in pieces {
        let chars: Vec<char> = piece.text.chars().collect();
        let mut taken = 0;

        while let Some((at, label)) = waiting.peek().filter(|(at, _)| *at < cell + chars.len()) {
            let split = at.saturating_sub(cell).max(taken);
            result.push(TextSpan { text: chars[taken..split].iter().collect(), color: piece.color });
            result.push(TextSpan { text: label.to_string(), color });
            taken = split;
            waiting.next();
        }

        result.push(TextSpan { text: chars[taken..].iter().collect(), color: piece.color });
        cell += chars.len();
    }

    result.extend(waiting.map(|(_, label)| TextSpan { text: label.to_string(), color }));
    result.retain(|span| !span.text.is_empty());
    result
}

/// The part of a line in `cells`, in the same colours.
pub(super) fn cut_pieces(pieces: &[TextSpan], cells: Range<usize>) -> Vec<TextSpan> {
    let (mut skip, mut room) = (cells.start, cells.len());
    let mut spans = Vec::with_capacity(pieces.len());

    for piece in pieces {
        let length = piece.text.chars().count();

        if skip >= length {
            skip -= length;
            continue;
        }

        let text: String = piece.text.chars().skip(skip).take(room).collect();
        room -= text.chars().count();
        skip = 0;
        spans.push(TextSpan { text, color: piece.color });

        if room == 0 {
            break;
        }
    }

    spans
}

fn paint_carets(frame: &EditorFrame, painter: &mut Painter) {
    let rope = frame.document.rope();
    let metrics = painter.metrics;
    let color = if frame.focused { painter.theme.caret } else { painter.theme.text_dim };

    for selection in frame.view.selections.items() {
        let point = rope.offset_to_point(selection.head);

        if !frame.is_visible(point.line) {
            continue;
        }

        let at = frame.place(point.line, point.column, &metrics);
        let caret = Rect::new(at.x, at.y + 1.0, 2.0, metrics.line - 2.0);
        painter.fill(caret.intersect(&frame.text), color);

        if caret.y >= frame.text.y && frame.focused && *selection == frame.view.selections.primary() {
            painter.scene.caret = Some(caret);
        }
    }
}

/// The minimap, and which part of it the editor shows.
fn paint_minimap(ide: &Ide, painter: &mut Painter) {
    let Some(((strip, spread), picture)) = ide.geometry.minimap.zip(ide.minimap_spread()).zip(ide.editors.minimap.picture()) else {
        return;
    };
    painter.fill(strip, painter.theme.editor_bg);
    painter.fill(Rect::new(strip.x, strip.y, 1.0, strip.h), painter.theme.border);
    painter.fill(spread.slider, painter.theme.hover);
    painter.scene.picture((Rect::new(strip.x, strip.y, picture.width as f32, picture.height as f32), strip), picture, false);
    painter.scene.hit(strip, Target::Minimap);
    painter.scene.node("minimap", "The whole file in small", strip);
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_runner::{Problem, Severity};

    #[test]
    fn a_problem_that_names_only_a_line_underlines_its_text() {
        let rope = Rope::from_str("func a() {\n\tfail(now)\n\n}\n");
        let columns = |line, column| {
            let (message, path, source) = Default::default();
            underlined(&rope, &Problem { severity: Severity::Error, message, path, line, column, source })
        };
        assert_eq!(columns(2, 1), 1..10, "all of `fail(now)`");
        assert_eq!(columns(2, 7), 6..9, "the word `now`");
        assert_eq!(columns(1, 1), 0..4, "a word that begins the line");
        assert_eq!(columns(3, 1), 0..1, "an empty line");
    }
}
