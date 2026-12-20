//! The trees of the Debug tool window: variables and watches. Rows are
//! kept flat, a child right after its parent with a larger depth.

use super::VarRow;
use aide_dap::Variable;
use std::collections::{BTreeMap, BTreeSet};

/// Which tree a row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TreeKind {
    Variables,
    Watches,
}

/// What the trees showed at the previous stop: a value that differs now
/// is marked as changed, and what was expanded opens again.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Memory {
    values: BTreeMap<String, String>,
    expanded: BTreeSet<String>,
}

impl Memory {
    /// Notes the values and the expanded rows under `prefix`, replacing
    /// what was noted there before.
    pub fn remember(&mut self, prefix: &str, rows: &[VarRow]) {
        if rows.is_empty() {
            return;
        }

        self.values.retain(|path, _| !path.starts_with(prefix));
        self.expanded.retain(|path| !path.starts_with(prefix));

        for index in 0..rows.len() {
            let path = path_of(prefix, rows, index);

            if rows[index].expanded {
                self.expanded.insert(path.clone());
            }

            self.values.insert(path, rows[index].variable.value.clone());
        }
    }

    /// Whether the row at `path` was expanded at the previous stop.
    pub fn was_open(&self, path: &str) -> bool {
        self.expanded.contains(path)
    }

    fn has_changed(&self, path: &str, value: &str) -> bool {
        self.values.get(path).is_some_and(|old| old != value)
    }
}

/// Names from the root to row `index`, joined: the identity of a row
/// across stops.
pub fn path_of(prefix: &str, rows: &[VarRow], index: usize) -> String {
    let mut names = vec![rows[index].variable.name.as_str()];
    let mut depth = rows[index].depth;

    for row in rows[..index].iter().rev() {
        if depth == 0 {
            break;
        }

        if row.depth < depth {
            names.push(row.variable.name.as_str());
            depth = row.depth;
        }
    }

    names.reverse();
    format!("{prefix}{}", names.join("\u{1}"))
}

/// Index after the last descendant of row `index`.
pub fn subtree_end(rows: &[VarRow], index: usize) -> usize {
    let depth = rows[index].depth;
    rows.iter().skip(index + 1).position(|row| row.depth <= depth).map_or(rows.len(), |offset| index + 1 + offset)
}

/// Index of the row that row `index` is a child of.
pub fn parent_of(rows: &[VarRow], index: usize) -> Option<usize> {
    let depth = rows.get(index)?.depth;
    (0..index).rev().find(|candidate| rows[*candidate].depth < depth)
}

/// Removes the descendants of row `index`.
pub fn collapse(rows: &mut Vec<VarRow>, index: usize) {
    let end = subtree_end(rows, index);
    rows.drain(index + 1..end);
}

/// The expanded row that waits for the children of `reference`.
fn unfilled(rows: &[VarRow], reference: i64) -> Option<usize> {
    (0..rows.len()).find(|index| {
        let row = &rows[*index];
        let has_children = rows.get(index + 1).is_some_and(|next| next.depth > row.depth);
        row.expanded && row.variable.reference == reference && !has_children
    })
}

/// Some debuggers list a variable once per line of its scope
/// (`total @ main.rs:7`, `total @ main.rs:8`). Entries that are the same
/// variable with the same value become one, under its plain name.
pub fn merge_repeated(variables: Vec<Variable>) -> Vec<Variable> {
    let plain = |variable: &Variable| variable.name.split(" @ ").next().unwrap_or_default().trim().to_string();
    let same = |a: &Variable, b: &Variable| plain(a) == plain(b) && a.value == b.value && a.type_name == b.type_name;
    let mut merged: Vec<Variable> = Vec::new();

    for variable in variables {
        let repeats = variable.name.contains(" @ ");
        let agrees = |other: &Variable| plain(other) != plain(&variable) || same(other, &variable);

        match merged.iter().position(|other| repeats && same(other, &variable)) {
            Some(first) if merged.iter().all(agrees) => merged[first].name = plain(&variable),
            _ => merged.push(variable),
        }
    }

    merged
}

/// What [`fill`] needs besides the rows.
pub struct Filling<'a> {
    pub prefix: &'a str,
    pub memory: &'a Memory,
    pub reference: i64,
    pub variables: Vec<Variable>,
}

/// Puts the children of `reference` under the row that asked for them.
/// Returns the references of children that were expanded at the previous
/// stop and must be fetched to open again; `None` when no row waits.
pub fn fill(rows: &mut Vec<VarRow>, filling: Filling) -> Option<Vec<i64>> {
    let index = unfilled(rows, filling.reference)?;
    let depth = rows[index].depth + 1;
    let count = filling.variables.len();
    let children = filling.variables.into_iter().map(|variable| VarRow { depth, variable, expanded: false, changed: false });
    rows.splice(index + 1..index + 1, children);
    let mut wanted = Vec::new();

    for child in index + 1..index + 1 + count {
        let path = path_of(filling.prefix, rows, child);
        let row = &mut rows[child];
        row.changed = filling.memory.has_changed(&path, &row.variable.value);

        if row.variable.reference > 0 && filling.memory.was_open(&path) {
            row.expanded = true;
            wanted.push(row.variable.reference);
        }
    }

    Some(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(name: &str, value: &str, reference: i64) -> Variable {
        Variable { name: name.into(), value: value.into(), type_name: String::new(), reference }
    }

    fn row(depth: usize, name: &str, value: &str, reference: i64) -> VarRow {
        VarRow { depth, variable: variable(name, value, reference), expanded: false, changed: false }
    }

    fn scope() -> Vec<VarRow> {
        let mut rows = vec![row(0, "Locals", "", 100)];
        rows[0].expanded = true;
        rows
    }

    #[test]
    fn children_go_under_the_row_that_asked_and_paths_name_them() {
        let mut rows = scope();
        let memory = Memory::default();
        let filling = Filling { prefix: "v/", memory: &memory, reference: 100, variables: vec![variable("point", "{..}", 200), variable("n", "1", 0)] };
        assert_eq!(fill(&mut rows, filling), Some(Vec::new()));
        rows[1].expanded = true;
        let filling = Filling { prefix: "v/", memory: &memory, reference: 200, variables: vec![variable("x", "3", 0)] };
        fill(&mut rows, filling);
        assert_eq!(rows.iter().map(|row| row.depth).collect::<Vec<_>>(), [0, 1, 2, 1]);
        assert_eq!(path_of("v/", &rows, 2), "v/Locals\u{1}point\u{1}x");
        assert_eq!((parent_of(&rows, 2), parent_of(&rows, 3), parent_of(&rows, 0)), (Some(1), Some(0), None));
        assert_eq!(subtree_end(&rows, 1), 3);
        collapse(&mut rows, 0);
        assert_eq!(rows.len(), 1);
        let nobody = Filling { prefix: "v/", memory: &memory, reference: 999, variables: Vec::new() };
        assert_eq!(fill(&mut rows, nobody), None);
    }

    #[test]
    fn a_variable_listed_once_per_line_is_shown_once() {
        let listed = vec![variable("limit", "10", 0), variable("total @ main.rs:7", "1", 0), variable("total @ main.rs:8", "1", 0)];
        let names = |list: Vec<Variable>| list.into_iter().map(|variable| variable.name).collect::<Vec<_>>();
        assert_eq!(names(merge_repeated(listed)), ["limit", "total"]);
        let shadowed = vec![variable("x @ a.rs:1", "1", 0), variable("x @ a.rs:5", "2", 0)];
        assert_eq!(names(merge_repeated(shadowed)), ["x @ a.rs:1", "x @ a.rs:5"]);
    }

    #[test]
    fn the_next_stop_marks_changed_values_and_reopens_what_was_expanded() {
        let mut rows = scope();
        let mut memory = Memory::default();
        let first = vec![variable("point", "{..}", 200), variable("n", "1", 0), variable("m", "5", 0)];
        fill(&mut rows, Filling { prefix: "v/", memory: &memory, reference: 100, variables: first });
        rows[1].expanded = true;
        memory.remember("v/", &rows);
        memory.remember("v/", &[]);
        let mut rows = scope();
        let second = vec![variable("point", "{..}", 300), variable("n", "2", 0), variable("m", "5", 0), variable("new", "0", 0)];
        let wanted = fill(&mut rows, Filling { prefix: "v/", memory: &memory, reference: 100, variables: second });
        assert_eq!(wanted, Some(vec![300]), "the structure opens again, under its new reference");
        assert_eq!(
            rows.iter().map(|row| (row.variable.name.as_str(), row.changed, row.expanded)).collect::<Vec<_>>(),
            [("Locals", false, true), ("point", false, true), ("n", true, false), ("m", false, false), ("new", false, false)]
        );
    }
}
