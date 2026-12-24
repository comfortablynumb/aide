//! Breakpoints on data: the program stops when a value is written. They
//! name a place in the memory of one run, so they end with it.

use super::tree::{self, TreeKind};
use crate::ide::Ide;
use aide_dap::{DataBreakpoint, VerifiedBreakpoint};

impl Ide {
    /// Stops when the selected variable is written; one that does so
    /// already stops no more.
    pub fn break_on_change(&mut self) -> Result<(), String> {
        let line = self.selected_tree_line().ok_or("select a variable in the Debug tool window first")?;
        let label = self.selected_expression().unwrap_or_default();
        let rows = self.debug.rows_of(line.kind);
        let name = rows[line.index].variable.name.clone();
        let container = tree::parent_of(rows, line.index).map(|parent| rows[parent].variable.reference);

        match (container, line.kind) {
            (None, TreeKind::Variables) => Err("a scope has no value to watch; select a variable".to_string()),
            _ => self.find_data(&label, (container, &name)),
        }
    }

    /// The same for an expression of the selected frame.
    pub fn break_on_change_of(&mut self, expression: &str) -> Result<(), String> {
        self.find_data(expression, (None, expression))
    }

    fn find_data(&mut self, label: &str, place: (Option<i64>, &str)) -> Result<(), String> {
        if self.debug.stop.is_none() {
            return Err("the program is not paused in the debugger".to_string());
        }

        if !self.debug.abilities().data_breakpoints {
            return Err("this debugger cannot stop when a value changes".to_string());
        }

        let frame = self.debug.current_frame().map(|frame| frame.id);
        self.debug.data_said = None;
        self.with_session(|session| session.find_data(label, place, frame));
        Ok(())
    }

    /// The debugger told what it calls the data, or that it cannot.
    pub(super) fn data_found(&mut self, label: String, id: Result<String, String>) {
        let id = match id {
            Ok(id) => id,
            Err(reason) => {
                let text = format!("Cannot stop when {label} changes: {reason}");
                self.debug.data_said = Some(Err(text.clone()));
                return self.set_status(text);
            }
        };
        let known = self.debug.data.iter().position(|breakpoint| breakpoint.id == id);

        if let Some(index) = known {
            self.debug.data.remove(index);
            self.set_status(format!("{label} no longer stops the program"));
        } else {
            self.set_status(format!("The program stops when {label} changes"));
            self.debug.data.push(DataBreakpoint { id, label });
        }

        self.debug.data_said = Some(Ok(self.status.clone()));
        self.send_data_breakpoints();
    }

    fn send_data_breakpoints(&mut self) {
        let list = self.debug.data.clone();
        self.with_session(|session| session.set_data_breakpoints(&list));
        self.request_redraw();
    }

    /// A processor watches few places at once: what it refused goes.
    pub(super) fn data_verdict(&mut self, verdicts: &[VerifiedBreakpoint]) {
        let refused = verdicts.iter().position(|verdict| !verdict.verified).filter(|index| *index < self.debug.data.len());

        if let Some(index) = refused {
            let gone = self.debug.data.remove(index);
            self.set_status(format!("Cannot stop when {} changes: {}", gone.label, verdicts[index].message));
        }
    }

    /// Removes the breakpoint on data `index`.
    pub(crate) fn drop_data_breakpoint(&mut self, index: usize) -> Result<(), String> {
        if index >= self.debug.data.len() {
            return Err("that breakpoint is gone already".to_string());
        }

        let gone = self.debug.data.remove(index);
        self.set_status(format!("{} no longer stops the program", gone.label));
        self.send_data_breakpoints();
        Ok(())
    }

    pub(crate) fn clear_data_breakpoints(&mut self) {
        if !self.debug.data.is_empty() {
            self.debug.data.clear();
            self.send_data_breakpoints();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::debug::test_support::{event, paused, paused_with, respond};
    use serde_json::{json, Value};

    #[test]
    fn a_variable_stops_the_program_when_it_changes_until_asked_again() {
        assert!(paused().break_on_change_of("point").is_err(), "the adapter must be able to");
        let mut ide = paused_with(json!({ "supportsDataBreakpoints": true }));
        ide.click_debug_tree(0, false);
        ide.break_on_change().unwrap();
        respond(&mut ide, 9, json!({ "dataId": "20/4", "description": "4 bytes" }));
        assert_eq!((ide.debug.data.len(), ide.status.as_str()), (1, "The program stops when point changes"));
        assert!(ide.breakpoint_items("").iter().any(|item| item.label == "point"));
        respond(&mut ide, 10, json!({ "breakpoints": [{ "verified": true }] }));
        ide.break_on_change_of("point").unwrap();
        respond(&mut ide, 11, json!({ "dataId": "20/4" }));
        assert!(ide.debug.data.is_empty());
        ide.break_on_change_of("point").unwrap();
        respond(&mut ide, 13, json!({ "dataId": "20/4" }));
        respond(&mut ide, 14, json!({ "breakpoints": [{ "verified": false, "message": "no free register" }] }));
        assert!(ide.debug.data.is_empty() && ide.status.ends_with("no free register"));
        ide.break_on_change_of("4").unwrap();
        respond(&mut ide, 15, json!({ "dataId": null, "description": "not in memory" }));
        assert_eq!(ide.status, "Cannot stop when 4 changes: not in memory");
        ide.break_on_change_of("point").unwrap();
        respond(&mut ide, 16, json!({ "dataId": "20/4" }));
        event(&mut ide, "terminated", Value::Null);
        assert!(ide.debug.data.is_empty(), "it names a place in the memory of that run");
    }
}
