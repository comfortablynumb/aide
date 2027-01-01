//! List-style tool windows: their rows, selection, scrolling and jumps.

use crate::ide::{Focus, Ide, PanelState};
use crate::run::Location;
use aide_lang::ParsedFile;
use aide_runner::{Problem, Severity, Stream};
use aide_text::RopeExt;
use aide_ui::DockSide;
use aide_workspace::relative_to;

const MAX_SYNTAX_PROBLEMS: usize = 50;

/// How a row is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Dim,
    Error,
    Warning,
    Link,
    Good,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelLine {
    pub text: String,
    pub tone: Tone,
    pub location: Option<Location>,
}

impl PanelState {
    /// The selected rows, first to last.
    pub fn selection(&self) -> Option<std::ops::RangeInclusive<usize>> {
        let selected = self.selected?;
        let anchor = self.anchor.unwrap_or(selected);
        Some(selected.min(anchor)..=selected.max(anchor))
    }
}

impl Ide {
    pub fn panel_title(id: &str) -> String {
        let mut title: String = id.chars().take(1).flat_map(char::to_uppercase).collect();
        title.push_str(&id[id.len().min(1)..]);
        title
    }

    /// Number of rows of a tool window.
    pub fn panel_len(&self, id: &str) -> usize {
        match id {
            "run" => self.run.output.len(),
            "problems" => self.problem_rows().len(),
            "usages" if self.lsp.refactor.preview.is_some() => self.lsp.refactor.preview.as_ref().map_or(0, |preview| preview.len()),
            "usages" => self.lsp.calls.as_ref().map_or(self.lsp.usages.len(), |tree| tree.rows.len()),
            "debug" => self.debug_lines().len(),
            "git" => self.git_text().len(),
            "terminal" => self.terminal.lines.len() + 1,
            _ => 0,
        }
    }

    /// Rows `first..first + count` of a tool window.
    pub fn panel_lines(&self, id: &str, first: usize, count: usize) -> Vec<PanelLine> {
        match id {
            "run" => self.run.output.iter().skip(first).take(count).map(run_line).collect(),
            "problems" => self.problem_rows().into_iter().skip(first).take(count).collect(),
            "usages" if self.lsp.refactor.preview.is_some() => {
                let root = self.workspace.as_ref().map_or("", |workspace| workspace.root.as_str());
                self.lsp.refactor.preview.iter().flat_map(|preview| preview.lines(root, (first, count))).collect()
            }
            "usages" if self.lsp.calls.is_some() => {
                self.lsp.calls.iter().flat_map(|tree| &tree.rows).skip(first).take(count).map(|row| self.call_line(row)).collect()
            }
            "usages" => self.lsp.usages.iter().skip(first).take(count).map(|usage| self.usage_line(usage)).collect(),
            "debug" => self.debug_lines().into_iter().skip(first).take(count).collect(),
            "git" => self.git_text().iter().skip(first).take(count).cloned().collect(),
            "terminal" => self.terminal_lines().into_iter().skip(first).take(count).collect(),
            _ => Vec::new(),
        }
    }

    fn usage_line(&self, usage: &crate::lsp::Usage) -> PanelLine {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let text = format!("{}:{}  {}", relative_to(&usage.location.path, root), usage.location.line, usage.text);
        PanelLine { text, tone: Tone::Normal, location: Some(usage.location.clone()) }
    }

    /// Build problems followed by syntax errors of the open files.
    pub fn all_problems(&self) -> Vec<Problem> {
        self.collect_problems(|_| true)
    }

    fn collect_problems(&self, wanted: impl Fn(&str) -> bool) -> Vec<Problem> {
        let known = self.run.problems.iter().filter(|problem| wanted(&problem.path));
        let checked = self.run.checks.problems().filter(|problem| wanted(&problem.path));
        let served = self.lsp.diagnostics.iter().filter(|(path, _)| wanted(path)).flat_map(|(_, problems)| problems);
        let mut problems: Vec<Problem> = known.chain(checked).chain(served).cloned().collect();

        for index in self.editors.document_tabs() {
            let Some(document) = self.editors.document(index) else {
                continue;
            };
            let Some(path) = &document.path else {
                continue;
            };

            if !wanted(path) || self.lsp.diagnostics.contains_key(path) {
                continue;
            }

            for issue in document.syntax_issues(MAX_SYNTAX_PROBLEMS) {
                let point = document.rope().offset_to_point(document.rope().byte_to_char(issue.byte_range.start.min(document.rope().len_bytes())));
                problems.push(Problem {
                    severity: Severity::Error,
                    message: issue.message,
                    path: path.clone(),
                    line: point.line + 1,
                    column: point.column + 1,
                    source: "syntax".into(),
                });
            }
        }

        problems
    }

    /// Problems located in one file.
    pub fn problems_in(&self, path: &str) -> Vec<Problem> {
        self.collect_problems(|other| other == path)
    }

    /// The tool window that keyboard commands in a panel act on.
    fn focused_panel(&self) -> Option<String> {
        match &self.focus {
            Focus::Panel(id) => Some(id.clone()),
            _ => self.dock.area(DockSide::Bottom).visible().map(str::to_string),
        }
    }

    pub(crate) fn show_panel(&mut self, window: &str) {
        self.dock.show(window);
        self.focus = Focus::Panel(window.to_string());

        if window == "terminal" {
            self.ensure_shell();
        }
    }

    /// A press on a row selects it and opens its place in the source;
    /// with Shift it selects the rows up to it. Dragging selects more.
    pub(crate) fn click_panel_row(&mut self, window: &str, (index, extend): (usize, bool)) {
        self.focus = Focus::Panel(window.to_string());
        self.input.dragging = Some(crate::target::Target::PanelRow { window: window.to_string(), index });

        if window == "git" {
            self.focus_git(crate::git::GitPane::Content);
        }

        if extend {
            return self.extend_panel_selection(window, index);
        }

        let state = self.panels.entry(window.to_string()).or_default();
        (state.selected, state.anchor) = (Some(index), None);
        self.activate_panel_selection();
    }

    /// Selects the rows from the one selected first to `index`.
    pub(crate) fn extend_panel_selection(&mut self, window: &str, index: usize) {
        let last = self.panel_len(window).saturating_sub(1);
        let state = self.panels.entry(window.to_string()).or_default();
        state.anchor = state.anchor.or(state.selected).or(Some(index));
        state.selected = Some(index.min(last));
        state.detached = true;

        if window == "git" {
            self.reveal_git_line(index.min(last));
        }

        self.request_redraw();
    }

    /// Shift+Up and Shift+Down: one row more or less.
    pub(crate) fn step_panel_selection(&mut self, delta: isize) {
        let Some(window) = self.focused_panel() else {
            return;
        };
        let at = self.panels.get(&window).and_then(|state| state.selected).unwrap_or(0);
        self.extend_panel_selection(&window, (at as isize + delta).max(0) as usize);
    }

    pub(crate) fn select_whole_panel(&mut self) {
        let Some(window) = self.focused_panel() else {
            return;
        };
        let last = self.panel_len(&window).saturating_sub(1);
        let state = self.panels.entry(window).or_default();
        (state.anchor, state.selected, state.detached) = (Some(0), Some(last), true);
        self.request_redraw();
    }

    pub(crate) fn panel_has_selection(&self, window: &str) -> bool {
        self.panels.get(window).is_some_and(|state| state.selected.is_some())
    }

    /// Copies the selected rows of the tool window with the keyboard, or
    /// all of them when none is selected. Returns how many.
    pub fn copy_panel(&mut self) -> Result<usize, String> {
        let window = self.focused_panel().ok_or("no tool window is open")?;
        let selection = self.panels.get(&window).and_then(PanelState::selection).unwrap_or(0..=self.panel_len(&window).saturating_sub(1));
        let rows = match window == "git" && self.vcs.ui.tab.has_diff() {
            true => self.vcs.ui.diff.as_text(),
            false => self.panel_lines(&window, *selection.start(), selection.end() + 1 - selection.start()),
        };

        if rows.is_empty() {
            return Err("there is nothing to copy".to_string());
        }

        self.copy_rows(&rows);
        Ok(rows.len())
    }

    /// Puts rows of text on the clipboard.
    pub(crate) fn copy_rows(&mut self, rows: &[PanelLine]) {
        let text: Vec<&str> = rows.iter().map(|row| row.text.as_str()).collect();
        self.services.clipboard.set(&text.join("\n"));
        self.set_status(format!("Copied {} line{}", rows.len(), if rows.len() == 1 { "" } else { "s" }));
    }

    /// Ctrl+C over rows selected in a window whose keys go to a field;
    /// the selection is then dropped, so that the next one is the field's.
    pub(crate) fn panel_copy_key(&mut self, window: &str, press: &aide_ui::KeyPress) -> bool {
        let copies = press.key == aide_ui::Key::Char('c') && press.modifiers.ctrl;

        if !copies || !self.panel_has_selection(window) || self.copy_panel().is_err() {
            return false;
        }

        self.drop_panel_selection(window);
        true
    }

    pub(crate) fn drop_panel_selection(&mut self, window: &str) {
        if let Some(state) = self.panels.get_mut(window) {
            (state.selected, state.anchor) = (None, None);
        }
    }

    pub(crate) fn scroll_panel(&mut self, window: &str, delta: isize) {
        if window == "git" {
            return self.scroll_git(crate::git::GitPane::Content, delta);
        }

        let last = self.panel_len(window).saturating_sub(1);
        let state = self.panels.entry(window.to_string()).or_default();
        state.scroll = ((state.scroll as isize + delta).max(0) as usize).min(last);
        state.detached = delta < 0 || state.detached;
    }

    pub(crate) fn move_panel_selection(&mut self, delta: isize) {
        let Some(window) = self.focused_panel() else {
            return;
        };
        let last = self.panel_len(&window).saturating_sub(1) as isize;
        let is_git = window == "git";
        let state = self.panels.entry(window).or_default();
        let current = state.selected.map_or(if delta > 0 { -1 } else { last + 1 }, |selected| selected as isize);
        let selected = (current + delta).clamp(0, last.max(0)) as usize;
        (state.selected, state.anchor) = (Some(selected), None);
        state.detached = true;
        state.scroll = state.scroll.min(selected);

        if is_git {
            self.reveal_git_line(selected);
        }

        self.request_redraw();
    }

    /// Opens the source position of the selected row, if it has one.
    pub(crate) fn activate_panel_selection(&mut self) {
        let Some(window) = self.focused_panel() else {
            return;
        };
        let selected = self.panels.get(&window).and_then(|state| state.selected);

        let location = selected.and_then(|index| self.panel_lines(&window, index, 1).pop()).and_then(|line| line.location);

        if let Some(location) = location {
            if let Err(error) = self.open_location(&location) {
                self.set_status(error.to_string());
            }
        }
    }

    pub(crate) fn caret_line(&self) -> usize {
        let pair = self.editors.active_document().zip(self.editors.active_view());
        pair.map_or(0, |(document, view)| document.rope().offset_to_point(view.selections.primary().head).line)
    }

    /// Puts the caret at the start of a line (0-based) and shows it.
    pub(crate) fn caret_to_line(&mut self, line: usize) {
        if let Some((document, view)) = self.editors.active_pair_mut() {
            let start = document.rope().line_start(line.min(document.rope().line_count().saturating_sub(1)));
            view.selections = aide_text::SelectionSet::single(aide_text::Selection::cursor(start));
            view.center_cursor(document.rope());
        }

        self.request_redraw();
    }

    /// Recomputes the run markers when the active document or the lines
    /// shown changed. Only those lines are looked at: this runs after
    /// every keystroke.
    pub(crate) fn refresh_entries(&mut self) {
        let Some(tab) = self.editors.active.and_then(|index| self.editors.tabs.get(index)) else {
            self.entries = Default::default();
            return;
        };
        let Some(document) = self.editors.active_document() else {
            return;
        };
        let first = tab.view.scroll_line;
        let rope = document.rope();
        let last = (tab.view.end_line(rope) + 1).min(rope.len_lines());
        let key = Some((tab.doc, document.syntax_version(), first..last));

        if self.entries.key == key {
            return;
        }

        let bytes = rope.line_to_byte(first.min(last))..rope.line_to_byte(last);
        let items = self.entry_points_in(document, Some(bytes));
        self.entries = crate::ide::EntryCache { key, items };
    }

    /// The `main` and test functions of a document, which get run markers.
    pub(crate) fn entry_points_of(&self, document: &aide_editor::Document) -> Vec<aide_lang::EntryPoint> {
        self.entry_points_in(document, None)
    }

    /// The entry points among the given bytes of a document.
    pub(crate) fn entry_points_in(&self, document: &aide_editor::Document, range: Option<std::ops::Range<usize>>) -> Vec<aide_lang::EntryPoint> {
        let support = document.language.as_deref().and_then(|name| self.languages.support(name)).cloned();
        let parsed = document.grammar().zip(document.tree()).zip(document.path.as_deref());

        match (support, parsed) {
            (Some(support), Some(((grammar, tree), path))) => support.entry_points(&ParsedFile { path, grammar, tree, rope: document.rope(), range }),
            _ => Vec::new(),
        }
    }
}

fn run_line(line: &crate::run::OutputLine) -> PanelLine {
    let tone = match (line.stream, &line.location) {
        (_, Some(_)) => Tone::Link,
        (Stream::Info, None) => Tone::Dim,
        (Stream::Stderr, None) if line.text.starts_with("error") => Tone::Error,
        (Stream::Stderr, None) if line.text.starts_with("warning") => Tone::Warning,
        _ => Tone::Normal,
    };
    PanelLine { text: line.text.clone(), tone, location: line.location.clone() }
}
