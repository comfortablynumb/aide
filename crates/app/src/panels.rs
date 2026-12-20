//! List-style tool windows: their rows, selection, scrolling and jumps.

use crate::ide::{Focus, Ide};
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
            "usages" => self.lsp.usages.len(),
            "debug" => self.debug_lines().len(),
            "agent" => self.agent_rows().len(),
            "git" => self.git_lines().len(),
            "terminal" => self.terminal.lines.len() + 1,
            _ => 0,
        }
    }

    /// Rows `first..first + count` of a tool window.
    pub fn panel_lines(&self, id: &str, first: usize, count: usize) -> Vec<PanelLine> {
        match id {
            "run" => self.run.output.iter().skip(first).take(count).map(run_line).collect(),
            "problems" => self.problem_rows().into_iter().skip(first).take(count).collect(),
            "usages" => self.lsp.usages.iter().skip(first).take(count).map(|usage| self.usage_line(usage)).collect(),
            "debug" => self.debug_lines().into_iter().skip(first).take(count).collect(),
            "agent" => self.agent_rows().into_iter().skip(first).take(count).map(|(line, _)| line).collect(),
            "git" => self.git_lines().into_iter().skip(first).take(count).collect(),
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
        let mut problems = self.run.problems.clone();
        problems.extend(self.lsp.diagnostics.values().flatten().cloned());

        for index in self.editors.document_tabs() {
            let Some(document) = self.editors.document(index) else {
                continue;
            };
            let Some(path) = &document.path else {
                continue;
            };

            if self.lsp.diagnostics.contains_key(path) {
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
        self.all_problems().into_iter().filter(|problem| problem.path == path).collect()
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
    }

    pub(crate) fn click_panel_row(&mut self, window: &str, index: usize) {
        self.focus = Focus::Panel(window.to_string());
        self.panels.entry(window.to_string()).or_default().selected = Some(index);
        self.activate_panel_selection();
    }

    pub(crate) fn scroll_panel(&mut self, window: &str, delta: isize) {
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
        let state = self.panels.entry(window).or_default();
        let current = state.selected.map_or(if delta > 0 { -1 } else { last + 1 }, |selected| selected as isize);
        let selected = (current + delta).clamp(0, last.max(0)) as usize;
        state.selected = Some(selected);
        state.detached = true;
        state.scroll = state.scroll.min(selected);
        self.request_redraw();
    }

    /// Opens the source position of the selected row, if it has one.
    pub(crate) fn activate_panel_selection(&mut self) {
        let Some(window) = self.focused_panel() else {
            return;
        };
        let selected = self.panels.get(&window).and_then(|state| state.selected);

        if let ("agent", Some(index)) = (window.as_str(), selected) {
            return self.activate_agent_row(index);
        }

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
        let key = Some((tab.doc, document.syntax_version(), first));

        if self.entries.key == key {
            return;
        }

        let rope = document.rope();
        let last = (first + tab.view.visible_lines + 2).min(rope.len_lines());
        let bytes = rope.line_to_byte(first.min(last))..rope.line_to_byte(last);
        let items = self.entry_points_in(document, Some(bytes));
        self.entries = crate::ide::EntryCache { key, items };
    }

    /// The `main` and test functions of a document, which get run markers.
    pub(crate) fn entry_points_of(&self, document: &aide_editor::Document) -> Vec<aide_lang::EntryPoint> {
        self.entry_points_in(document, None)
    }

    /// The entry points among the given bytes of a document.
    fn entry_points_in(&self, document: &aide_editor::Document, range: Option<std::ops::Range<usize>>) -> Vec<aide_lang::EntryPoint> {
        let support = document.language.as_deref().and_then(|name| self.languages.entry(name)).map(|entry| entry.support.clone());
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
