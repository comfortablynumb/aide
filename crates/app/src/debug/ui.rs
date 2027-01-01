//! The Debug tool window: a toolbar, the frames on the left, the
//! variables and watches as a tree on the right, and the console.

use super::tree::{self, TreeKind};
use super::VarRow;
use crate::fields::FieldId;
use crate::ide::{Focus, Ide};
use crate::text_field::{FieldKey, TextField};
use crate::util::{reveal, rows_in};
use aide_ui::{Key, KeyPress, Rect};

/// Height of the row with the view tabs and the step buttons.
pub const TOOLBAR: f32 = 30.0;
const MIN_FRAMES: f32 = 150.0;
const MIN_TREE: f32 = 220.0;
/// Width of the registers beside the machine code.
const REGISTERS: f32 = 320.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DebugView {
    /// Frames and variables.
    #[default]
    Variables,
    Console,
    Memory,
    /// Machine code and registers.
    Code,
}

/// The list that Up and Down move in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DebugPane {
    Frames,
    #[default]
    Tree,
    Memory,
    Code,
    Registers,
}

/// Where the parts of the Debug tool window are in the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DebugRects {
    pub toolbar: Rect,
    /// The row that names the paused thread.
    pub thread: Rect,
    pub frames: Rect,
    pub splitter: Rect,
    /// The field for an expression to evaluate or watch.
    pub input: Rect,
    pub tree: Rect,
    pub console: Rect,
    pub code: Rect,
    pub registers: Rect,
}

impl DebugRects {
    /// Lays the window out in `body`, the panel below its tab header.
    pub fn new(mut body: Rect, share: f32, row: f32) -> Self {
        let toolbar = body.take_top(TOOLBAR);
        let console = body;
        let widest = (body.w - MIN_TREE).max(MIN_FRAMES);
        let mut frames = body.take_left((body.w * share).clamp(MIN_FRAMES, widest).round());
        let splitter = Rect::new(frames.right() - 3.0, frames.y, 6.0, frames.h);
        let thread = frames.take_top(row);
        let input = body.take_top(row + 4.0);
        let mut code = console;
        let registers = code.take_right((console.w * 0.4).min(REGISTERS));
        Self { code, registers, toolbar, thread, frames, splitter, input, tree: body, console }
    }
}

/// A row of the tree on the right: a watch or a variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeLine {
    pub kind: TreeKind,
    /// Index in the rows of its tree.
    pub index: usize,
    /// Indentation on screen.
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DebugUi {
    pub view: DebugView,
    /// Part of the width the frames take.
    pub frames_share: f32,
    pub frames_scroll: usize,
    pub tree_scroll: usize,
    pub console_scroll: usize,
    /// The user scrolled the console away from its end.
    pub console_detached: bool,
    /// The console is shown while the program runs, and the variables
    /// when it pauses: the user has not chosen a view.
    pub(crate) until_stop: bool,
    pub pane: DebugPane,
    /// Selected line of the tree.
    pub selected: Option<usize>,
    /// Text of the expression field, and whether keys go to it.
    pub input: TextField,
    pub typing: bool,
    pub rects: DebugRects,
}

impl Default for DebugUi {
    fn default() -> Self {
        Self {
            view: DebugView::default(),
            frames_share: 0.3,
            frames_scroll: 0,
            tree_scroll: 0,
            console_scroll: 0,
            console_detached: false,
            until_stop: false,
            pane: DebugPane::default(),
            selected: None,
            input: TextField::default(),
            typing: false,
            rects: DebugRects::default(),
        }
    }
}

impl DebugUi {
    /// The program paused.
    pub(crate) fn show_stop(&mut self) {
        if std::mem::take(&mut self.until_stop) {
            self.view = DebugView::Variables;
        }
    }

    /// Scrolls the frames so that frame `index` shows.
    pub(crate) fn reveal_frame(&mut self, index: usize) {
        self.frames_scroll = reveal(self.frames_scroll, index, rows_in(self.rects.frames, 24.0));
    }

    /// Keeps the scroll positions inside their lists.
    fn clamp(&mut self, counts: Counts, row: f32, line: f32) {
        let last = |count: usize, area: Rect, height: f32| count.saturating_sub(rows_in(area, height));
        self.frames_scroll = self.frames_scroll.min(last(counts.frames, self.rects.frames, row));
        self.tree_scroll = self.tree_scroll.min(last(counts.tree, self.rects.tree, row));
        self.selected = self.selected.filter(|_| counts.tree > 0).map(|selected| selected.min(counts.tree.saturating_sub(1)));
        let end = last(counts.console, self.rects.console, line);

        if self.console_scroll >= end || !self.console_detached {
            self.console_detached = false;
            self.console_scroll = end;
        }
    }
}

/// Lengths of the three lists of the window.
#[derive(Debug, Clone, Copy)]
struct Counts {
    frames: usize,
    tree: usize,
    console: usize,
}

/// The first scope's rows without the scope itself: its variables stand
/// at the top level, as the locals do in other debuggers.
fn variable_lines(rows: &[VarRow]) -> Vec<TreeLine> {
    let flattened = rows.first().filter(|scope| scope.expanded).map(|_| tree::subtree_end(rows, 0));
    let line = |index: usize| {
        let inside = flattened.is_some_and(|end| index < end);
        TreeLine { kind: TreeKind::Variables, index, depth: rows[index].depth - usize::from(inside) }
    };
    (usize::from(flattened.is_some())..rows.len()).map(line).collect()
}

impl Ide {
    /// The lines of the tree: the watches, then the variables.
    pub fn debug_tree(&self) -> Vec<TreeLine> {
        let watches = self.debug.watch_rows.iter().enumerate().map(|(index, row)| TreeLine { kind: TreeKind::Watches, index, depth: row.depth });
        watches.chain(variable_lines(&self.debug.rows)).collect()
    }

    pub fn debug_row(&self, line: TreeLine) -> &VarRow {
        &self.debug.rows_of(line.kind)[line.index]
    }

    /// First line of the error of the watch whose root is `line`.
    pub fn watch_error(&self, line: TreeLine) -> Option<&str> {
        let root = line.kind == TreeKind::Watches && self.debug_row(line).depth == 0;
        let watch = self.debug.watch_of_row(line.index).filter(|_| root)?;
        let error = self.debug.watches[watch].result.as_ref()?.as_ref().err()?;
        Some(error.lines().next().unwrap_or_default().trim_start_matches("error: ").trim())
    }

    pub(crate) fn selected_tree_line(&self) -> Option<TreeLine> {
        self.debug.ui.selected.and_then(|selected| self.debug_tree().get(selected).copied())
    }

    /// Places the parts of the window in `body` and fits the scrolling.
    pub(crate) fn layout_debug(&mut self, body: Rect) {
        let counts = Counts { frames: self.debug.frames.len(), tree: self.debug_tree().len(), console: self.debug.console.len() };
        let (row, line) = (self.metrics.row, self.metrics.line);
        let ui = &mut self.debug.ui;
        ui.rects = DebugRects::new(body, ui.frames_share, row);
        ui.clamp(counts, row, line);
        self.debug.terminal.lay_out(ui.rects.console, (line, self.metrics.cell));
    }

    pub(crate) fn show_debug_view(&mut self, view: DebugView) {
        self.debug.ui.view = view;
        (self.debug.ui.typing, self.debug.ui.until_stop) = (false, false);
        self.focus = Focus::Panel("debug".into());
        self.refresh_low();
    }

    pub(crate) fn click_debug_frame(&mut self, index: usize) {
        self.focus = Focus::Panel("debug".into());
        self.debug.ui.pane = DebugPane::Frames;
        self.debug.ui.typing = false;
        self.select_frame(index);
        self.focus = Focus::Panel("debug".into());
    }

    /// A click on a line of the tree selects it; on its arrow, or twice,
    /// it expands or collapses it.
    pub(crate) fn click_debug_tree(&mut self, line: usize, toggle: bool) {
        self.focus = Focus::Panel("debug".into());
        let ui = &mut self.debug.ui;
        ui.pane = DebugPane::Tree;
        ui.typing = false;
        ui.selected = Some(line);

        if toggle {
            self.toggle_selected_line();
        }
    }

    /// A press of the left button on a part of the window; false when
    /// `target` is not one.
    pub(crate) fn click_debug(&mut self, target: &Option<crate::target::Target>, clicks: u8) -> bool {
        use crate::target::Target;

        match target {
            Some(Target::DebugView(view)) => self.show_debug_view(*view),
            Some(Target::DebugFrame(index)) => self.click_debug_frame(*index),
            Some(Target::DebugLine(line)) => self.click_debug_tree(*line, clicks >= 2),
            Some(Target::DebugArrow(line)) => self.click_debug_tree(*line, true),
            Some(Target::DebugInstruction(index)) => {
                self.focus = Focus::Panel("debug".into());

                if clicks >= 2 {
                    self.open_instruction(*index);
                }
            }
            Some(Target::DebugInput) => self.focus_debug_input(),
            Some(Target::DebugSplitter) => self.input.dragging = target.clone(),
            Some(Target::DebugThread) => crate::commands::open_popup(self, crate::popup::PopupMode::Threads),
            Some(Target::DebugPane(pane)) => {
                self.focus = Focus::Panel("debug".into());
                self.debug.ui.pane = *pane;
                self.debug.ui.typing = false;
            }
            _ => return false,
        }

        true
    }

    pub(crate) fn focus_debug_input(&mut self) {
        self.focus = Focus::Panel("debug".into());

        if self.debug.ui.view != DebugView::Memory {
            self.debug.ui.view = DebugView::Variables;
        }

        self.debug.ui.typing = true;
    }

    fn toggle_selected_line(&mut self) {
        if let Some(line) = self.selected_tree_line() {
            self.toggle_tree_row(line.kind, line.index);
        }
    }

    /// Expands (`open`) or collapses the selected line; collapsing a
    /// line that is closed moves to its parent.
    fn open_selected_line(&mut self, open: bool) {
        let Some(line) = self.selected_tree_line() else {
            return;
        };
        let rows = self.debug.rows_of(line.kind);

        if rows[line.index].expanded != open && rows[line.index].variable.reference > 0 {
            return self.toggle_tree_row(line.kind, line.index);
        }

        let parent = tree::parent_of(rows, line.index).filter(|_| !open);
        let lines = self.debug_tree();

        if let Some(position) = parent.and_then(|parent| lines.iter().position(|other| other.kind == line.kind && other.index == parent)) {
            self.debug.ui.selected = Some(position);
        }
    }

    pub(crate) fn scroll_debug(&mut self, pane: DebugPane, delta: isize) {
        match self.debug.ui.view {
            DebugView::Memory => return self.scroll_memory(delta),
            DebugView::Code if pane != DebugPane::Registers => return self.scroll_code(delta),
            _ => {}
        }

        let ui = &mut self.debug.ui;
        let moved = |scroll: usize| (scroll as isize + delta).max(0) as usize;

        match (ui.view, pane) {
            (DebugView::Console, _) => {
                ui.console_scroll = moved(ui.console_scroll);
                ui.console_detached = true;
            }
            (_, DebugPane::Frames) => ui.frames_scroll = moved(ui.frames_scroll),
            (_, DebugPane::Registers) => {
                let low = &mut self.debug.low;
                low.registers_scroll = moved(low.registers_scroll).min(low.registers.len().saturating_sub(1));
            }
            _ => ui.tree_scroll = moved(ui.tree_scroll),
        }
    }

    pub(crate) fn drag_debug_splitter(&mut self, x: f32) {
        let ui = &mut self.debug.ui;
        let body = ui.rects.console;

        if body.w > 0.0 {
            ui.frames_share = ((x - body.x) / body.w).clamp(0.12, 0.75);
        }
    }

    /// Moves the selection of the focused list by `delta` rows.
    fn move_debug_selection(&mut self, delta: isize) {
        let row = self.metrics.row;

        if self.debug.ui.pane == DebugPane::Frames {
            let last = self.debug.frames.len().saturating_sub(1) as isize;
            let next = (self.debug.frame as isize + delta).clamp(0, last.max(0)) as usize;
            return self.click_debug_frame(next);
        }

        let last = self.debug_tree().len().saturating_sub(1) as isize;
        let ui = &mut self.debug.ui;
        let current = ui.selected.map_or(if delta > 0 { -1 } else { last + 1 }, |selected| selected as isize);
        let selected = (current + delta).clamp(0, last.max(0)) as usize;
        ui.selected = Some(selected);
        ui.tree_scroll = reveal(ui.tree_scroll, selected, rows_in(ui.rects.tree, row));
    }

    /// Enter in the expression field: evaluates it, or with `watch`
    /// keeps it as a watch.
    pub(crate) fn submit_debug_input(&mut self, watch: bool) {
        if self.debug.ui.view == DebugView::Memory {
            let place = self.debug.ui.input.to_string();

            if let Err(error) = self.show_memory(&place) {
                self.set_status(error);
            }

            return;
        }

        let expression = self.debug.ui.input.take();

        match watch {
            true => self.add_watch(&expression),
            false => self.evaluate_once(&expression),
        }

        self.debug.ui.tree_scroll = 0;
    }

    fn debug_input_key(&mut self, press: &KeyPress) -> bool {
        match (press.key, press.modifiers.is_command()) {
            (Key::Enter, _) => self.submit_debug_input(press.modifiers.ctrl),
            (Key::Escape, _) => self.debug.ui.typing = false,
            (Key::Down, false) if self.debug.ui.view == DebugView::Variables => {
                self.debug.ui.typing = false;
                self.move_debug_selection(1);
            }
            _ => return self.type_in(FieldId::Expression, press) != FieldKey::Ignored,
        }

        true
    }

    fn debug_list_key(&mut self, press: &KeyPress) -> bool {
        let in_tree = self.debug.ui.pane == DebugPane::Tree;

        match (press.key, &press.text) {
            (Key::Up, _) => self.move_debug_selection(-1),
            (Key::Down, _) => self.move_debug_selection(1),
            (Key::PageUp, _) => self.move_debug_selection(-10),
            (Key::PageDown, _) => self.move_debug_selection(10),
            (Key::Left, _) if in_tree => self.open_selected_line(false),
            (Key::Right, _) if in_tree => self.open_selected_line(true),
            (Key::Enter, _) if in_tree => self.toggle_selected_line(),
            (Key::Delete, _) if in_tree => self.remove_selected_watch(),
            (Key::Tab, _) => self.debug.ui.pane = if in_tree { DebugPane::Frames } else { DebugPane::Tree },
            (Key::Escape | Key::Enter | Key::Left | Key::Right | Key::Delete | Key::Backspace, _) => return false,
            (_, Some(text)) => {
                self.debug.ui.typing = true;
                self.debug.ui.input.insert(text);
            }
            _ => return false,
        }

        true
    }

    /// Keys of the Debug tool window; false when the key is not its own
    /// (function keys and shortcuts go on to the keymap).
    pub(crate) fn debug_key(&mut self, press: &KeyPress) -> bool {
        if self.focus != Focus::Panel("debug".into()) {
            return false;
        }

        let used = match (self.debug.ui.view, self.debug.ui.typing) {
            (DebugView::Memory, true) => self.debug_input_key(press),
            (DebugView::Console | DebugView::Memory | DebugView::Code, _) => match press.key {
                Key::Up | Key::PageUp => self.scroll_debug_keys(-1, press.key),
                Key::Down | Key::PageDown => self.scroll_debug_keys(1, press.key),
                _ => false,
            },
            (_, true) => self.debug_input_key(press),
            (_, false) if press.modifiers.is_command() => false,
            (_, false) => self.debug_list_key(press),
        };

        if used {
            self.request_redraw();
        }

        used
    }

    fn scroll_debug_keys(&mut self, direction: isize, key: Key) -> bool {
        let page = rows_in(self.debug.ui.rects.console, self.metrics.line) as isize - 1;
        let step = if matches!(key, Key::PageUp | Key::PageDown) { page.max(1) } else { 1 };
        self.scroll_debug(DebugPane::Tree, direction * step);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::test_support::{paused, respond};
    use aide_ui::Modifiers;
    use serde_json::json;

    fn press(key: Key, text: Option<&str>) -> KeyPress {
        KeyPress { key, modifiers: Modifiers::NONE, text: text.map(str::to_string) }
    }

    fn names(ide: &Ide) -> Vec<(usize, String)> {
        ide.debug_tree().iter().map(|line| (line.depth, ide.debug_row(*line).variable.name.clone())).collect()
    }

    #[test]
    fn the_window_is_split_into_toolbar_frames_and_tree() {
        let rects = DebugRects::new(Rect::new(0.0, 100.0, 1000.0, 300.0), 0.3, 24.0);
        assert_eq!((rects.toolbar.h, rects.frames.w, rects.thread.h), (TOOLBAR, 300.0, 24.0));
        assert_eq!((rects.tree.x, rects.tree.y, rects.input.y), (300.0, 158.0, 130.0));
        let narrow = DebugRects::new(Rect::new(0.0, 0.0, 300.0, 300.0), 0.9, 24.0);
        assert_eq!(narrow.frames.w, MIN_FRAMES);
        assert_eq!((reveal(0, 12, 5), reveal(9, 3, 5), reveal(2, 4, 5)), (8, 3, 2));
    }

    #[test]
    fn locals_stand_at_the_top_level_and_keys_walk_the_tree() {
        let mut ide = paused();
        ide.focus = Focus::Panel("debug".into());
        assert_eq!(names(&ide), [(0, "point".to_string()), (0, "Registers".to_string())]);
        assert!(ide.debug_key(&press(Key::Down, None)));
        assert!(ide.debug_key(&press(Key::Right, None)));
        respond(&mut ide, 9, json!({ "variables": [{ "name": "x", "value": "1" }, { "name": "y", "value": "2" }] }));
        assert_eq!(names(&ide)[..3], [(0, "point".to_string()), (1, "x".to_string()), (1, "y".to_string())]);
        ide.debug_key(&press(Key::Down, None));
        ide.debug_key(&press(Key::Left, None));
        assert_eq!(ide.debug.ui.selected, Some(0), "Left on a leaf goes to its parent");
        ide.debug_key(&press(Key::Left, None));
        assert_eq!(names(&ide).len(), 2);
        assert!(!ide.debug_key(&press(Key::F(8), None)), "shortcuts go on to the keymap");
        ide.debug_key(&press(Key::Tab, None));
        assert_eq!(ide.debug.ui.pane, DebugPane::Frames);
    }

    #[test]
    fn typing_goes_to_the_expression_field_and_enter_evaluates() {
        let mut ide = paused();
        ide.focus = Focus::Panel("debug".into());

        for letter in ["t", "o"] {
            ide.debug_key(&press(Key::Char('t'), Some(letter)));
        }

        assert_eq!((ide.debug.ui.typing, ide.debug.ui.input.as_str()), (true, "to"));
        ide.debug_key(&press(Key::Backspace, None));
        ide.debug_key(&press(Key::Enter, None));
        assert_eq!((ide.debug.watches[0].expression.as_str(), ide.debug.watches[0].temporary), ("t", true));
        ide.debug.ui.input = "total".into();
        ide.debug_key(&KeyPress { key: Key::Enter, modifiers: Modifiers::CTRL, text: None });
        assert_eq!((ide.debug.watches.len(), ide.debug.watches[1].temporary), (2, false));
        ide.click_debug_tree(1, false);
        ide.debug_key(&press(Key::Delete, None));
        assert_eq!(ide.debug.watches.len(), 1);
    }
}
