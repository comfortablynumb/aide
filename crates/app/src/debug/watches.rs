//! Watches: expressions evaluated again at every stop, each the root of
//! a tree like a variable. "Evaluate" is a watch that lasts until the
//! next evaluation.

use super::tree;
use super::{VarRow, Watch, WATCH_PREFIX};
use crate::ide::Ide;
use aide_dap::Variable;

/// The row of a watch before or without a value.
fn watch_row(watch: &Watch) -> VarRow {
    let variable = match &watch.result {
        Some(Ok(variable)) => Variable { name: watch.expression.clone(), ..variable.clone() },
        _ => Variable { name: watch.expression.clone(), ..Default::default() },
    };
    VarRow { depth: 0, variable, expanded: false, changed: false }
}

impl super::DebugState {
    /// Index in the watch rows of the root row of watch `watch`.
    pub(crate) fn watch_root(&self, watch: usize) -> Option<usize> {
        self.watch_rows.iter().enumerate().filter(|(_, row)| row.depth == 0).nth(watch).map(|(index, _)| index)
    }

    /// The watch that the watch row `index` belongs to.
    pub(crate) fn watch_of_row(&self, index: usize) -> Option<usize> {
        let roots = self.watch_rows.iter().take(index + 1).filter(|row| row.depth == 0).count();
        roots.checked_sub(1).filter(|_| index < self.watch_rows.len())
    }

    /// Replaces the tree of watch `watch` by its root row alone.
    fn reset_watch_row(&mut self, watch: usize) -> Option<usize> {
        let root = self.watch_root(watch)?;
        tree::collapse(&mut self.watch_rows, root);
        self.watch_rows[root] = watch_row(&self.watches[watch]);
        Some(root)
    }

    /// Without a paused program the watches have no children to show.
    pub(crate) fn fold_watches(&mut self) {
        self.watch_rows.retain(|row| row.depth == 0);

        for row in &mut self.watch_rows {
            row.expanded = false;
            row.changed = false;
            row.variable.reference = 0;
        }
    }
}

impl Ide {
    /// Adds a watch and evaluates it if the program is paused.
    pub fn add_watch(&mut self, expression: &str) {
        self.insert_watch(expression, false);
    }

    /// Evaluates an expression once: its result stands first among the
    /// watches until the next evaluation.
    pub fn evaluate_once(&mut self, expression: &str) {
        self.insert_watch(expression, true);
    }

    fn insert_watch(&mut self, expression: &str, temporary: bool) {
        let expression = expression.trim();

        if expression.is_empty() {
            return;
        }

        let stale: Vec<usize> = (0..self.debug.watches.len()).rev().collect();

        for index in stale {
            let watch = &self.debug.watches[index];

            if watch.expression == expression || (temporary && watch.temporary) {
                self.remove_watch(index);
            }
        }

        let watch = Watch { expression: expression.to_string(), result: None, temporary };
        let at = if temporary { 0 } else { self.debug.watches.len() };
        let row_at = self.debug.watch_root(at).unwrap_or(self.debug.watch_rows.len());
        self.debug.watch_rows.insert(row_at, watch_row(&watch));
        self.debug.watches.insert(at, watch);
        let frame = self.debug.current_frame().map(|frame| frame.id);

        if self.debug.stop.is_some() {
            self.with_session(|session| session.evaluate(expression, frame, "watch"));
        }

        self.request_redraw();
    }

    /// Removes watch `index` and its tree.
    pub fn remove_watch(&mut self, index: usize) {
        let Some(root) = self.debug.watch_root(index) else {
            return;
        };
        let end = tree::subtree_end(&self.debug.watch_rows, root);
        self.debug.watch_rows.drain(root..end);
        self.debug.watches.remove(index);
        self.request_redraw();
    }

    /// Asks for the value of every watch in the selected frame.
    pub(crate) fn evaluate_watches(&mut self) {
        let expressions: Vec<String> = self.debug.watches.iter().map(|watch| watch.expression.clone()).collect();
        let frame = self.debug.current_frame().map(|frame| frame.id);

        if self.debug.stop.is_none() {
            return;
        }

        self.with_session(|session| {
            for expression in &expressions {
                session.evaluate(expression, frame, "watch");
            }
        });
    }

    pub(super) fn debug_evaluated(&mut self, expression: String, result: Result<Variable, String>) {
        let matching: Vec<usize> = (0..self.debug.watches.len()).filter(|index| self.debug.watches[*index].expression == expression).collect();

        for watch in matching {
            self.show_watch_result(watch, result.clone());
        }

        self.debug_hover_result(&expression, &result);
        self.memory_result(&expression, &result);
        self.debug.evaluations.insert(expression, result);
    }

    /// Shows the new value of a watch; a structure that was open at the
    /// previous stop is opened again.
    fn show_watch_result(&mut self, watch: usize, result: Result<Variable, String>) {
        let debug = &mut self.debug;
        let before = debug.watches[watch].result.as_ref().and_then(|result| result.as_ref().ok()).map(|variable| variable.value.clone());
        debug.watches[watch].result = Some(result);
        let Some(root) = debug.reset_watch_row(watch) else {
            return;
        };
        let path = tree::path_of(WATCH_PREFIX, &debug.watch_rows, root);
        let row = &mut debug.watch_rows[root];
        let failed = debug.watches[watch].result.as_ref().is_some_and(|result| result.is_err());
        row.changed = !failed && before.is_some_and(|before| before != row.variable.value);
        let reference = row.variable.reference;

        if reference > 0 && debug.memory.was_open(&path) {
            row.expanded = true;
            self.with_session(|session| session.variables(reference));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::debug::test_support::{paused, respond};
    use serde_json::json;

    #[test]
    fn watches_are_trees_and_an_evaluation_stands_first_until_the_next() {
        let mut ide = paused();
        ide.add_watch("point");
        respond(&mut ide, 9, json!({ "result": "{...}", "type": "struct point", "variablesReference": 300 }));
        ide.evaluate_once("total * 2");
        respond(&mut ide, 10, json!({ "result": "8", "type": "int" }));
        let names = |ide: &crate::ide::Ide| {
            ide.debug.watch_rows.iter().map(|row| (row.depth, row.variable.name.clone(), row.variable.value.clone())).collect::<Vec<_>>()
        };
        assert_eq!(names(&ide), [(0, "total * 2".to_string(), "8".to_string()), (0, "point".to_string(), "{...}".to_string())]);
        ide.toggle_tree_row(crate::debug::TreeKind::Watches, 1);
        respond(&mut ide, 11, json!({ "variables": [{ "name": "x", "value": "1" }] }));
        assert_eq!((ide.debug.watch_rows.len(), ide.debug.watch_of_row(2), ide.debug.watch_root(1)), (3, Some(1), Some(1)));
        ide.evaluate_once("total");
        assert_eq!(ide.debug.watches.iter().map(|watch| watch.expression.as_str()).collect::<Vec<_>>(), ["total", "point"]);
        ide.remove_watch(1);
        assert_eq!((ide.debug.watches.len(), ide.debug.watch_rows.len()), (1, 1));
        ide.add_watch("  ");
        assert_eq!(ide.debug.watches.len(), 1);
    }
}
