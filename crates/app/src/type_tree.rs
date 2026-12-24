//! The type hierarchy of languages whose server has none: what the
//! `impl` blocks it finds say. For a type these are the traits it
//! implements, for a trait the types that do.

use crate::calls::Relation;
use crate::ide::Ide;
use aide_lsp::{CallItem, LspLocation, Pending, Request};
use aide_text::{Rope, RopeExt};

/// Lines an `impl` header can go over.
const HEADER_LINES: usize = 12;

/// The trait and the type of `impl<T> Trait<T> for Type<T> where ...`.
fn impl_parts(header: &str) -> Option<(&str, &str)> {
    let rest = header.trim_start().trim_start_matches("unsafe ").strip_prefix("impl")?;
    let mut depth = 0;
    // The parameters of the block itself come first.
    let end = rest.char_indices().find(|(_, letter)| {
        depth += i32::from(*letter == '<') - i32::from(*letter == '>');
        depth == 0
    });
    let rest = if rest.starts_with('<') { &rest[end?.0 + 1..] } else { rest };
    let (of, kind) = rest.split_once(" for ")?;
    let kind = kind.split(" where ").next()?.split('{').next()?;
    Some((of.trim().trim_start_matches('!'), kind.trim()))
}

fn header_at(rope: &Rope, line: usize) -> String {
    let mut header = String::new();

    for at in line..rope.line_count().min(line + HEADER_LINES) {
        let text = rope.line_text(at);
        header.push_str(text.trim());
        header.push(' ');

        if text.contains('{') {
            break;
        }
    }

    header
}

/// What an `impl` block found at `place` adds to the tree. A derived
/// trait has no block: its name in the `derive` stands for it.
fn item_of(place: &LspLocation, rope: &Rope, relation: Relation) -> Option<CallItem> {
    let start = place.range.start.line;
    let header = header_at(rope, start);
    let name = match (impl_parts(&header), relation) {
        (Some((of, _)), Relation::Supertypes) => of.to_string(),
        (Some((_, kind)), _) => kind.to_string(),
        // The methods of the type itself come from no trait.
        (None, _) if header.starts_with("impl") || place.range.end.line != start => return None,
        (None, _) => {
            let (from, to) = (place.range.start.character, place.range.end.character);
            rope.line_text(start).chars().skip(from).take(to.saturating_sub(from)).collect()
        }
    };
    let kind = if relation == Relation::Supertypes { "trait" } else { "type" };
    let item = CallItem { name, kind, detail: String::new(), path: place.path.clone(), range: place.range, raw: serde_json::Value::Null };
    Some(item).filter(|item| !item.name.trim().is_empty())
}

impl Ide {
    /// The types or traits of the `impl` blocks at `places`.
    pub(crate) fn implemented(&self, places: &[LspLocation], relation: Relation) -> Vec<CallItem> {
        let mut items = Vec::with_capacity(places.len());
        let mut last: Option<(&str, Rope)> = None;

        for place in places {
            if last.as_ref().is_none_or(|(path, _)| *path != place.path) {
                let read = || self.services.fs.read_to_string(&place.path).map(|text| Rope::from_str(&text)).unwrap_or_default();
                last = Some((&place.path, self.rope_of(&place.path).cloned().unwrap_or_else(read)));
            }

            items.extend(last.as_ref().and_then(|(_, rope)| item_of(place, rope, relation)));
        }

        items
    }

    /// The server has no type hierarchy: asks for the `impl` blocks.
    pub(crate) fn ask_implementations(&mut self) {
        self.request_at_caret(Request::Implemented, aide_lsp::text_document_position);
    }

    /// The `impl` blocks of what is at the caret were found.
    pub(crate) fn show_implemented(&mut self, language: &str, pending: &Pending, places: &[LspLocation]) {
        let relation = self.lsp.relation;
        let items = self.implemented(places, relation);
        let root = self.editors.active_document().zip(self.editors.active_view()).map(|(document, view)| {
            let rope = document.rope();
            let word = aide_text::movement::word_range_at(rope, view.selections.primary().head);
            let start = aide_lsp::LspPosition::from_offset(rope, word.start);
            let name = rope.slice(word).to_string();
            CallItem {
                name,
                kind: "type",
                detail: String::new(),
                path: pending.path.clone(),
                range: aide_lsp::LspRange { start, end: start },
                raw: serde_json::Value::Null,
            }
        });

        match root.filter(|_| !items.is_empty()) {
            Some(root) => self.show_known_tree(language, (root, items)),
            None if relation == Relation::Supertypes => self.set_status("It implements no trait here; what a trait builds on is written after its name"),
            None => self.set_status("Nothing implements it here"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_lsp::{LspPosition, LspRange};
    use aide_workspace::MemoryFs;

    #[test]
    fn reads_the_trait_and_the_type_of_a_block() {
        assert_eq!(impl_parts("impl Show for Item {"), Some(("Show", "Item")));
        assert_eq!(impl_parts("unsafe impl<T: Into<u8>> Show<T> for Item<T> where T: Copy {"), Some(("Show<T>", "Item<T>")));
        assert_eq!((impl_parts("impl Item {"), impl_parts("struct Item;")), (None, None));
    }

    #[test]
    fn a_level_is_made_of_the_blocks_that_were_found() {
        let code = "#[derive(Debug)]\nstruct Item;\nimpl Show\n    for Item\n{\n}\nimpl Item {}\n";
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", code)));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide.caret_to_line(1);
        ide.edit(aide_editor::EditorAction::SetCursor { offset: 25, extend: false });
        let place = |line: usize, from: usize, to: usize| LspLocation {
            path: "/w/a.rs".into(),
            range: LspRange { start: LspPosition { line, character: from }, end: LspPosition { line, character: to } },
        };
        let places = [place(0, 9, 14), place(2, 0, 4), place(6, 0, 4)];
        let names = |relation: Relation| ide.implemented(&places, relation).into_iter().map(|item| item.name).collect::<Vec<_>>();
        assert_eq!((names(Relation::Supertypes), names(Relation::Subtypes)), (vec!["Debug".into(), "Show".into()], vec!["Debug".into(), "Item".to_string()]));
        ide.lsp.relation = Relation::Supertypes;
        let pending = Pending { id: 1, request: Request::Implemented, path: "/w/a.rs".into(), version: 1 };
        ide.show_implemented("rust", &pending, &places);
        let lines: Vec<String> = ide.panel_lines("usages", 0, 9).into_iter().map(|line| line.text).collect();
        assert_eq!(lines, ["   Item  a.rs:2", "      Debug  a.rs:1", "      Show  a.rs:3"]);
        ide.show_implemented("rust", &pending, &[]);
        assert!(ide.status.starts_with("It implements no trait"));
    }
}
