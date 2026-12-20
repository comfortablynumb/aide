//! Values of the paused frame's variables, shown in the editor after
//! the lines of the function that mention them.

use super::control::clean_name;
use super::{tree, VarRow};
use crate::ide::Ide;
use crate::util::{contains_word, truncate};
use aide_text::RopeExt;

/// Values shown on one line at most, and the length of one.
const PER_LINE: usize = 4;
const VALUE_CHARS: usize = 40;
/// Lines looked at above the paused line when the function is unknown.
const LINES_ABOVE: usize = 30;

/// The values to show after one line of the paused frame's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineValue {
    /// 0-based line.
    pub line: usize,
    pub text: String,
}

/// Name and value of the variables of the first scope, the innermost
/// one last where the debugger lists a shadowed name twice.
fn locals(rows: &[VarRow]) -> Vec<(String, String)> {
    let end = rows.first().map_or(0, |_| tree::subtree_end(rows, 0));
    let mut found: Vec<(String, String)> = Vec::new();

    for row in rows[..end].iter().filter(|row| row.depth == 1 && !row.variable.value.is_empty()) {
        let name = clean_name(&row.variable.name);
        found.retain(|(other, _)| *other != name);
        found.push((name, truncate(&row.variable.value, VALUE_CHARS)));
    }

    found
}

/// The values of the variables that `text` mentions, `a: 1, b: 2`.
fn values_on(text: &str, locals: &[(String, String)]) -> Option<String> {
    let mentioned: Vec<String> =
        locals.iter().filter(|(name, _)| contains_word(text, name)).take(PER_LINE).map(|(name, value)| format!("{name}: {value}")).collect();
    (!mentioned.is_empty()).then(|| mentioned.join(", "))
}

impl Ide {
    /// Works out again which values stand after which lines.
    pub(crate) fn refresh_inline_values(&mut self) {
        self.debug.inline = self.inline_values().unwrap_or_default();
    }

    fn inline_values(&self) -> Option<Vec<InlineValue>> {
        let frame = self.debug.current_frame()?;
        let path = frame.path.as_deref()?;
        let document = self.editors.find_path(path).and_then(|index| self.editors.document(index))?;
        let locals = locals(&self.debug.rows);
        let paused = frame.line.checked_sub(1)?;
        let is_function = |kind: &str| kind.contains("function") || kind.contains("method");
        let function = document.tree().and_then(|tree| aide_syntax::enclosing_rows(tree, paused, is_function));
        let first = function.map_or(paused.saturating_sub(LINES_ABOVE), |(first, _)| first);
        let rope = document.rope();
        let last = paused.min(rope.line_count().saturating_sub(1));
        let value = |line: usize| values_on(&rope.line_text(line), &locals).map(|text| InlineValue { line, text });
        Some((first..=last).filter_map(value).collect())
    }

    /// The values after `line` of the file at `path`, if it is the file
    /// of the paused frame.
    pub(crate) fn inline_value(&self, path: Option<&str>, line: usize) -> Option<&str> {
        let frame_path = self.debug.current_frame()?.path.as_deref()?;
        let values = &self.debug.inline;
        let found = values.binary_search_by_key(&line, |value| value.line).ok().filter(|_| path == Some(frame_path))?;
        Some(values[found].text.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::test_support::{paused, respond, SOURCE};
    use aide_dap::Variable;
    use serde_json::json;

    fn row(depth: usize, name: &str, value: &str) -> VarRow {
        VarRow {
            depth,
            variable: Variable { name: name.into(), value: value.into(), type_name: String::new(), reference: 0 },
            expanded: depth == 0,
            changed: false,
        }
    }

    #[test]
    fn the_innermost_of_shadowed_names_wins_and_lines_show_what_they_mention() {
        let rows = [row(0, "Locals", ""), row(1, "total @ main.rs:5", "0"), row(1, "limit", "10"), row(1, "total @ main.rs:8", "1"), row(0, "Globals", "")];
        let locals = locals(&rows);
        assert_eq!(locals, [("limit".to_string(), "10".to_string()), ("total".to_string(), "1".to_string())]);
        assert_eq!(values_on("for n in 1..=limit { total += n; }", &locals).as_deref(), Some("limit: 10, total: 1"));
        assert_eq!(values_on("subtotal();", &locals), None);
    }

    #[test]
    fn values_stand_after_the_lines_of_the_paused_function() {
        let mut ide = paused();
        ide.toggle_variable(0);
        ide.toggle_variable(0);
        respond(&mut ide, 9, json!({ "variables": [{ "name": "total", "value": "4", "type": "int" }] }));
        assert_eq!(ide.debug.inline, [InlineValue { line: 1, text: "total: 4".into() }]);
        assert_eq!(ide.inline_value(Some(SOURCE), 1), Some("total: 4"));
        assert_eq!((ide.inline_value(Some("/w/other.c"), 1), ide.inline_value(Some(SOURCE), 2)), (None, None));
    }
}
