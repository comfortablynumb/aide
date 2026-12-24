//! Actions of the Debug toolbar and of the tree's menu: rerun, run to
//! cursor, mute breakpoints, switch thread, change a value.

use super::tree::{self, TreeKind};
use super::ui::TreeLine;
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::text_field::TextField;
use aide_dap::{SourceBreakpoint, StepKind};
use aide_text::RopeExt;

impl Ide {
    /// The breakpoints the adapter gets for `path`: none of the user's
    /// while they are muted, plus the line "Run to Cursor" stops at.
    fn effective_breakpoints(&self, path: &str) -> Vec<SourceBreakpoint> {
        let debug = &self.debug;
        let mut list = debug.breakpoints.get(path).filter(|_| !debug.muted).cloned().unwrap_or_default();
        let run_to = debug.run_to.as_ref().filter(|(file, _)| file == path).map(|(_, line)| *line);

        if let Some(line) = run_to.filter(|line| list.iter().all(|breakpoint| breakpoint.line != *line)) {
            list.push(SourceBreakpoint::at(line));
            list.sort_by_key(|breakpoint| breakpoint.line);
        }

        list
    }

    /// Tells the adapter which breakpoints `path` has now.
    pub(crate) fn send_breakpoints(&mut self, path: &str) {
        let list = self.effective_breakpoints(path);
        self.debug.verified.remove(path);
        self.with_session(|session| session.set_breakpoints(path, &list));
    }

    /// Tells the adapter about every file with breakpoints.
    pub(crate) fn send_all_breakpoints(&mut self) {
        let run_to = self.debug.run_to.as_ref().map(|(path, _)| path.clone());
        let mut paths: Vec<String> = self.debug.breakpoints.keys().cloned().chain(run_to).collect();
        paths.sort();
        paths.dedup();

        for path in paths {
            self.send_breakpoints(&path);
        }
    }

    /// Debugs again what was debugged last, from the start.
    pub fn rerun_debug(&mut self) -> Result<(), String> {
        let config = self.debug.last.clone().ok_or("nothing has been debugged yet")?;
        self.debug_config(config)
    }

    /// Keeps the breakpoints but stops at none of them, or stops again.
    pub fn mute_breakpoints(&mut self, muted: bool) {
        self.debug.muted = muted;
        self.send_all_breakpoints();
        self.set_status(if muted { "Breakpoints are muted: the program does not stop at them" } else { "Breakpoints stop the program again" });
        self.request_redraw();
    }

    /// Resumes the paused program until it reaches `line` of `path`.
    pub fn run_to_line(&mut self, path: &str, line: usize) -> Result<(), String> {
        if self.debug.stop.is_none() {
            return Err("the program is not paused in the debugger".to_string());
        }

        self.debug.run_to = Some((path.to_string(), line));
        self.send_breakpoints(path);
        self.debug_step(StepKind::Continue)
    }

    /// Resumes until the line of the caret.
    pub fn run_to_cursor(&mut self) -> Result<(), String> {
        let document = self.editors.active_document().ok_or("no file is open")?;
        let path = document.path.clone().ok_or("the buffer has no file name")?;
        let head = self.editors.active_view().map_or(0, |view| view.selections.primary().head);
        let line = document.rope().offset_to_point(head).line + 1;
        self.run_to_line(&path, line)
    }

    /// The program stopped: the line of "Run to Cursor" has done its work.
    pub(crate) fn clear_run_to_cursor(&mut self) {
        if let Some((path, _)) = self.debug.run_to.take() {
            self.send_breakpoints(&path);
        }
    }

    /// Shows the frames of another thread of the paused program.
    pub fn select_thread(&mut self, id: i64) -> Result<(), String> {
        let debug = &mut self.debug;
        let stop = debug.stop.as_mut().ok_or("the program is not paused in the debugger")?;

        if debug.threads.iter().all(|thread| thread.id != id) {
            return Err(format!("the program has no thread {id}"));
        }

        stop.thread_id = id;
        debug.last_thread = id;
        debug.forget_rows();
        debug.frames.clear();
        debug.frame = 0;
        debug.ui.frames_scroll = 0;
        debug.loading = super::Loading { stack: true, scopes: true, locals: true };
        self.with_session(|session| session.stack_trace(id));
        Ok(())
    }

    /// Name of the thread whose frames are shown.
    pub fn debug_thread_name(&self) -> Option<String> {
        let id = self.debug.stop.as_ref()?.thread_id;
        let name = self.debug.threads.iter().find(|thread| thread.id == id).map(|thread| thread.name.clone());
        Some(name.filter(|name| !name.is_empty()).unwrap_or_else(|| format!("Thread {id}")))
    }

    /// Gives a variable of the paused program a new value.
    pub fn set_variable_value(&mut self, line: TreeLine, value: &str) -> Result<(), String> {
        if self.debug.stop.is_none() {
            return Err("the program is not paused in the debugger".to_string());
        }

        let rows = &self.debug.rows;
        let parent = tree::parent_of(rows, line.index).filter(|_| line.kind == TreeKind::Variables);
        let container = parent.map(|parent| rows[parent].variable.reference).ok_or("only a variable can be given a value, not a watch or a scope")?;
        let name = rows[line.index].variable.name.clone();
        self.with_session(|session| session.set_variable(container, &name, value.trim()));
        Ok(())
    }

    /// Gives the selected variable a new value.
    pub(crate) fn set_selected_value(&mut self, value: &str) -> Result<(), String> {
        let line = self.selected_tree_line().ok_or("select a variable in the Debug tool window first")?;
        self.set_variable_value(line, value)
    }

    /// Asks for a new value of the selected variable, starting from the
    /// one it has.
    pub(crate) fn prompt_for_value(&mut self) -> Result<(), String> {
        let line = self.selected_tree_line().ok_or("select a variable in the Debug tool window first")?;
        let current = self.debug_row(line).variable.value.clone();
        crate::commands::open_popup(self, crate::popup::PopupMode::SetValue);

        if let Some(popup) = &mut self.popup {
            popup.query = TextField::selected(current);
        }

        Ok(())
    }

    /// The threads of the paused program, for the thread chooser.
    pub(crate) fn thread_items(&self, query: &str) -> Vec<crate::popup::PopupItem> {
        let shown = self.debug.stop.as_ref().map(|stop| stop.thread_id);
        let wanted = query.to_lowercase();
        let item = |thread: &aide_dap::Thread| crate::popup::PopupItem {
            label: if thread.name.is_empty() { format!("Thread {}", thread.id) } else { thread.name.clone() },
            detail: if shown == Some(thread.id) { "shown".to_string() } else { format!("id {}", thread.id) },
            action: crate::popup::PopupAction::Thread(thread.id),
        };
        self.debug.threads.iter().map(item).filter(|item| item.label.to_lowercase().contains(&wanted)).collect()
    }

    /// Asks for the condition of the breakpoint at `line` of the active
    /// file; the breakpoint is set if the line has none.
    pub(crate) fn edit_breakpoint_condition(&mut self, line: usize) {
        self.edit_breakpoint(line, PopupMode::BreakpointCondition);
    }

    /// Asks for one part of the breakpoint at `line`, the one `mode` is
    /// the prompt of, starting from what it is.
    pub(crate) fn edit_breakpoint(&mut self, line: usize, mode: PopupMode) {
        let Some(path) = self.editors.active_document().and_then(|document| document.path.clone()) else {
            return self.set_status("The buffer has no file name");
        };
        let current = self.debug.breakpoint_at(&path, line).and_then(|breakpoint| match mode {
            PopupMode::BreakpointHits => breakpoint.hits.map(|hits| hits.to_string()),
            PopupMode::BreakpointLog => breakpoint.log_message.clone(),
            _ => breakpoint.condition.clone(),
        });
        self.debug.editing = Some((path, line));
        crate::commands::open_popup(self, mode);

        if let Some(popup) = &mut self.popup {
            popup.query = TextField::selected(current.unwrap_or_default());
        }
    }

    /// Enter in the condition prompt: the breakpoint stops when the
    /// condition holds, or always when it is empty.
    pub(crate) fn finish_breakpoint_condition(&mut self, text: &str) -> Result<(), String> {
        self.finish_breakpoint(PopupMode::BreakpointCondition, text)
    }

    /// Enter in one of the prompts for a breakpoint; nothing typed takes
    /// that part away.
    pub(crate) fn finish_breakpoint(&mut self, mode: PopupMode, text: &str) -> Result<(), String> {
        let text = Some(text.trim().to_string()).filter(|text| !text.is_empty());
        let hits = match (&text, mode) {
            (Some(text), PopupMode::BreakpointHits) => {
                Some(text.parse::<u32>().ok().filter(|hits| *hits > 0).ok_or_else(|| format!("`{text}` is not a number of times"))?)
            }
            _ => None,
        };
        let (path, line) = self.debug.editing.take().ok_or("no breakpoint is being edited")?;
        let mut breakpoint = self.debug.breakpoint_at(&path, line).cloned().unwrap_or_else(|| SourceBreakpoint::at(line));

        match mode {
            PopupMode::BreakpointHits => breakpoint.hits = hits,
            PopupMode::BreakpointLog => breakpoint.log_message = text,
            _ => breakpoint.condition = text,
        }

        self.set_breakpoint(&path, line, Some(breakpoint));
        Ok(())
    }

    /// Every breakpoint, for the Breakpoints list: Enter goes to its line.
    pub(crate) fn breakpoint_items(&self, query: &str) -> Vec<crate::popup::PopupItem> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let wanted = query.to_lowercase();
        let item = |path: &String, breakpoint: &SourceBreakpoint| crate::popup::PopupItem {
            label: format!("{}:{}", aide_workspace::relative_to(path, root), breakpoint.line),
            detail: breakpoint_detail(breakpoint),
            action: crate::popup::PopupAction::Jump(crate::run::Location { path: path.clone(), line: breakpoint.line, column: 1 }),
        };
        let all = self.debug.breakpoints.iter().flat_map(|(path, list)| list.iter().map(move |breakpoint| item(path, breakpoint)));
        let data = self.debug.data.iter().enumerate().map(|(index, breakpoint)| crate::popup::PopupItem {
            label: breakpoint.label.clone(),
            detail: "when it changes; Enter removes it".to_string(),
            action: crate::popup::PopupAction::DropData(index),
        });
        all.chain(data).filter(|item| item.label.to_lowercase().contains(&wanted)).collect()
    }

    /// Removes the watch the selected line belongs to.
    pub(crate) fn remove_selected_watch(&mut self) {
        let line = self.selected_tree_line().filter(|line| line.kind == TreeKind::Watches);

        if let Some(watch) = line.and_then(|line| self.debug.watch_of_row(line.index)) {
            self.remove_watch(watch);
        }
    }

    /// Expression that reads the selected line: the names from its root.
    pub(crate) fn selected_expression(&self) -> Option<String> {
        let line = self.selected_tree_line()?;
        let rows = self.debug.rows_of(line.kind);
        let mut names = vec![clean_name(&rows[line.index].variable.name)];
        let mut index = line.index;

        while let Some(parent) = tree::parent_of(rows, index) {
            // A scope ("Locals") is not part of the expression.
            if rows[parent].depth > 0 || line.kind == TreeKind::Watches {
                names.push(clean_name(&rows[parent].variable.name));
            }

            index = parent;
        }

        names.reverse();
        Some(join_expression(&names))
    }

    /// The frames of the paused thread as text, one per line.
    pub fn debug_stack_text(&self) -> String {
        let line = |frame: &aide_dap::Frame| match &frame.path {
            Some(path) => format!("{} ({}:{})", frame.name, path, frame.line),
            None => frame.name.clone(),
        };
        self.debug.frames.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// When a breakpoint stops, for the list.
fn breakpoint_detail(breakpoint: &SourceBreakpoint) -> String {
    let condition = breakpoint.condition.as_ref().map(|condition| format!("when {condition}"));
    let hits = breakpoint.hits.map(|hits| format!("from hit {hits} on"));
    let log = breakpoint.log_message.as_ref().map(|message| format!("logs {message}"));
    [condition, hits, log].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// A variable's name without what the debugger adds to tell shadowed
/// variables apart (`total @ main.rs:7`).
pub(crate) fn clean_name(name: &str) -> String {
    name.split(" @ ").next().unwrap_or(name).trim().to_string()
}

/// Joins names into an expression: `a.b`, and `a[0]` for elements.
fn join_expression(names: &[String]) -> String {
    let mut expression = String::new();

    for name in names {
        let element = name.starts_with('[') || name.chars().all(|letter| letter.is_ascii_digit());

        match (expression.is_empty(), element) {
            (true, _) => expression.push_str(name),
            (false, true) if name.starts_with('[') => expression.push_str(name),
            (false, true) => expression.push_str(&format!("[{name}]")),
            (false, false) => expression.push_str(&format!(".{name}")),
        }
    }

    expression
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::test_support::{event, paused, respond, SOURCE};
    use serde_json::{json, Value};

    #[test]
    fn expressions_are_built_from_the_names_down_the_tree() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(join_expression(&names(&["point", "x"])), "point.x");
        assert_eq!(join_expression(&names(&["items", "[2]", "name"])), "items[2].name");
        assert_eq!(join_expression(&names(&["items", "0"])), "items[0]");
        assert_eq!(clean_name("total @ main.rs:7"), "total");
    }

    #[test]
    fn muting_sends_no_breakpoints_and_run_to_cursor_adds_one_until_the_stop() {
        let mut ide = paused();
        assert!(ide.effective_breakpoints(SOURCE).iter().map(|breakpoint| breakpoint.line).eq([2]));
        ide.mute_breakpoints(true);
        assert!(ide.effective_breakpoints(SOURCE).is_empty());
        ide.run_to_line(SOURCE, 3).unwrap();
        assert!(ide.effective_breakpoints(SOURCE).iter().map(|breakpoint| breakpoint.line).eq([3]));
        event(&mut ide, "stopped", json!({ "reason": "breakpoint", "threadId": 7 }));
        assert!(ide.debug.run_to.is_none() && ide.effective_breakpoints(SOURCE).is_empty());
        ide.mute_breakpoints(false);
        assert_eq!(ide.effective_breakpoints(SOURCE).len(), 1);
    }

    #[test]
    fn a_value_is_set_through_the_scope_and_the_row_shows_it() {
        let mut ide = paused();
        let line = ide.debug_tree()[0];
        assert!(ide.set_variable_value(TreeLine { kind: TreeKind::Variables, index: 0, depth: 0 }, "1").is_err(), "a scope has no value");
        ide.set_variable_value(line, " 9 ").unwrap();
        respond(&mut ide, 9, json!({ "value": "9", "type": "int" }));
        let row = ide.debug_row(line);
        assert_eq!((row.variable.value.as_str(), row.changed), ("9", true));
        ide.click_debug_tree(0, false);
        assert_eq!(ide.selected_expression().as_deref(), Some("point"));
    }

    #[test]
    fn a_condition_is_set_from_the_gutter_and_the_list_shows_it() {
        let mut ide = paused();
        ide.edit_breakpoint_condition(3);
        assert_eq!(ide.popup.as_ref().map(|popup| popup.mode), Some(crate::popup::PopupMode::BreakpointCondition));
        ide.finish_breakpoint_condition(" total > 3 ").unwrap();
        let items = ide.breakpoint_items("");
        assert!(items[0].label.ends_with("main.c:2") && items[1].label.ends_with("main.c:3"));
        assert_eq!((items[0].detail.as_str(), items[1].detail.as_str()), ("", "when total > 3"));
        assert_eq!(ide.breakpoint_items(":3").len(), 1);
        ide.edit_breakpoint_condition(3);
        assert_eq!(ide.popup.as_ref().map(|popup| popup.query.as_str()), Some("total > 3"));
        ide.finish_breakpoint_condition("").unwrap();
        assert!(ide.debug.breakpoint_at(SOURCE, 3).is_some_and(|breakpoint| breakpoint.condition.is_none()));
    }

    #[test]
    fn a_hit_count_and_a_message_are_kept_beside_the_condition() {
        let mut ide = paused();
        ide.edit_breakpoint(2, PopupMode::BreakpointHits);
        assert!(ide.finish_breakpoint(PopupMode::BreakpointHits, "often").is_err());
        ide.finish_breakpoint(PopupMode::BreakpointHits, "5").unwrap();
        ide.edit_breakpoint(2, PopupMode::BreakpointLog);
        ide.finish_breakpoint(PopupMode::BreakpointLog, "total {total}").unwrap();
        ide.edit_breakpoint_condition(2);
        ide.finish_breakpoint_condition("total > 1").unwrap();
        assert_eq!(ide.breakpoint_items("")[0].detail, "when total > 1, from hit 5 on, logs total {total}");
        ide.edit_breakpoint(2, PopupMode::BreakpointHits);
        ide.finish_breakpoint(PopupMode::BreakpointHits, "").unwrap();
        assert_eq!(ide.debug.breakpoint_at(SOURCE, 2).and_then(|breakpoint| breakpoint.hits), None);
    }

    #[test]
    fn step_into_goes_on_through_code_without_source() {
        let mut ide = paused();
        ide.debug_step(StepKind::Into).unwrap();
        respond(&mut ide, 9, Value::Null);
        event(&mut ide, "stopped", json!({ "reason": "step", "threadId": 7 }));
        let thunk =
            json!({ "stackFrames": [{ "id": 71, "name": "0x7FF7", "line": 0 }, { "id": 70, "name": "main", "source": { "path": SOURCE }, "line": 2 }] });
        respond(&mut ide, 11, thunk.clone());
        assert_eq!(ide.debug.step_through, 2, "it stepped in again by itself");
        respond(&mut ide, 12, Value::Null);
        assert_eq!(ide.debug.phase(), "running");
        event(&mut ide, "stopped", json!({ "reason": "step", "threadId": 7 }));
        respond(&mut ide, 14, json!({ "stackFrames": [{ "id": 72, "name": "mean", "source": { "path": SOURCE }, "line": 3 }] }));
        assert_eq!((ide.debug.step_through, ide.debug.current_frame().map(|frame| frame.name.as_str())), (0, Some("mean")));
    }

    #[test]
    fn another_thread_shows_its_own_frames_and_rerun_starts_over() {
        let mut ide = paused();
        assert_eq!(ide.debug_thread_name().as_deref(), Some("main"));
        assert!(ide.select_thread(99).is_err());
        ide.debug.threads.push(aide_dap::Thread { id: 8, name: String::new() });
        ide.select_thread(8).unwrap();
        assert_eq!((ide.debug.frames.len(), ide.debug_thread_name().as_deref()), (0, Some("Thread 8")));
        respond(&mut ide, 9, json!({ "stackFrames": [{ "id": 80, "name": "worker", "source": { "path": SOURCE }, "line": 3, "column": 1 }] }));
        assert_eq!(ide.debug_stack_text(), format!("worker ({SOURCE}:3)"));
        ide.rerun_debug().unwrap();
        assert_eq!(ide.debug.phase(), "starting");
        event(&mut ide, "terminated", Value::Null);
    }
}
