//! Code assistance in the editor, driven by language server answers:
//! completion, quick documentation, navigation, rename and reformat.

use crate::ide::{Focus, Ide};
use crate::lsp::{Completion, HoverInfo, Usage};
use crate::popup::{Popup, PopupAction, PopupItem, PopupMode};
use crate::refactor::Order;
use crate::text_field::TextField;
use aide_editor::EditorAction;
use aide_lsp::{CompletionItem, Inserts, LspEvent, LspLocation, LspPosition, Pending, Request, SymbolInfo};
use aide_text::{is_word_char, Edit, Rope, RopeExt};
use aide_ui::{Key, KeyPress};
use serde_json::Value;

const COMPLETION_ROWS: usize = 10;
pub(crate) const MAX_SHOWN: usize = 200;

/// Start of the identifier that ends at `offset`.
pub(crate) fn word_start(rope: &Rope, offset: usize) -> usize {
    let mut start = offset;

    while start > 0 && rope.char_at(start - 1).is_some_and(is_word_char) {
        start -= 1;
    }

    start
}

/// Indices of the items matching `prefix`: the one it names in full
/// first, then those that start with it, then those that contain it, then those that start with its
/// first letter and have the others in order (`tup` finds `ToUpper`);
/// each group in the server's order.
pub(crate) fn filter_items(items: &[CompletionItem], prefix: &str) -> Vec<usize> {
    let needle = prefix.to_lowercase();
    let mut ranked: Vec<(u8, &str, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let candidate = item.filter_text.to_lowercase();
            let rank = match () {
                _ if candidate == needle => 0,
                _ if candidate.starts_with(&needle) => 1,
                _ if candidate.contains(&needle) => 2,
                _ if candidate.chars().next() == needle.chars().next() && is_subsequence(&needle, &candidate) => 3,
                _ => return None,
            };
            Some((rank, item.sort_text.as_str(), index))
        })
        .collect();
    ranked.sort();
    ranked.into_iter().take(MAX_SHOWN).map(|(_, _, index)| index).collect()
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    needle.chars().all(|wanted| chars.any(|c| c == wanted))
}

impl Completion {
    pub fn chosen(&self) -> Option<&CompletionItem> {
        self.shown.get(self.selected).and_then(|index| self.items.get(*index))
    }

    /// First row shown so the selection stays visible.
    pub fn first_visible(&self) -> usize {
        self.selected.saturating_sub(COMPLETION_ROWS - 1)
    }

    pub fn visible_rows() -> usize {
        COMPLETION_ROWS
    }
}

impl Ide {
    /// Caret of the active editor as a protocol position.
    fn caret_params(&self) -> Option<(usize, String, LspPosition)> {
        let index = self.editors.active?;
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let position = LspPosition::from_offset(document.rope(), view.selections.primary().head);
        Some((index, document.path.clone()?, position))
    }

    /// Sends a caret-based request; reports when no server can answer.
    pub(crate) fn request_at_caret(&mut self, request: Request, build: fn(&str, LspPosition) -> Value) -> bool {
        let sent = self.caret_params().and_then(|(index, path, position)| self.lsp_request(index, request, build(&path, position), false));

        if sent.is_none() {
            self.no_answer();
        }

        sent.is_some()
    }

    /// Takes away what floats over the text of a file: the completion
    /// list, quick documentation and parameter info.
    pub(crate) fn dismiss_assist(&mut self) {
        self.lsp.hover = None;
        self.quiet_hover();
        self.close_completion();
        self.lsp.signature = None;
    }

    /// Asks the language server what fits at the caret; without one
    /// that can answer, the words of the file are listed.
    pub fn request_completion(&mut self) {
        let params = self.caret_params();
        let sent =
            params.and_then(|(index, path, position)| self.lsp_request(index, Request::Completion, aide_lsp::text_document_position(&path, position), false));

        match sent {
            Some((_, id)) => self.expect_completions(id),
            None if !self.complete_from_words() => self.set_status("Nothing to complete here"),
            None => {}
        }
    }

    pub fn request_hover(&mut self) {
        self.request_at_caret(Request::Hover, aide_lsp::text_document_position);
    }

    pub fn go_to_definition(&mut self) {
        self.request_at_caret(Request::Definition, aide_lsp::text_document_position);
    }

    pub fn go_to_implementation(&mut self) {
        self.request_at_caret(Request::Implementation, aide_lsp::text_document_position);
    }

    pub fn go_to_type_definition(&mut self) {
        self.request_at_caret(Request::TypeDefinition, aide_lsp::text_document_position);
    }

    pub fn find_usages(&mut self) {
        self.request_at_caret(Request::References, aide_lsp::references);
    }

    pub fn file_structure(&mut self) {
        self.request_at_caret(Request::Symbols, |path, _| serde_json::json!({ "textDocument": aide_lsp::text_document(path) }));
    }

    /// What a formatter is asked for the active file, and its tab.
    pub(crate) fn formatting_params(&mut self) -> Option<(usize, serde_json::Value)> {
        let (index, path, _) = self.caret_params()?;
        let settings = self.editors.document(index).map(|document| document.settings.clone()).unwrap_or_default();
        Some((index, aide_lsp::formatting(&path, settings.indent_width, settings.indent_style == aide_workspace::IndentStyle::Spaces)))
    }

    /// Reformats the selected lines, or the whole file when nothing is
    /// selected.
    pub fn reformat(&mut self) {
        if self.has_selection() {
            return self.reformat_selection();
        }

        let Some((index, params)) = self.formatting_params() else {
            return;
        };

        if self.lsp_request(index, Request::Formatting, params, false).is_none() {
            self.no_answer();
        }
    }

    /// Opens the rename prompt for the symbol at the caret.
    pub fn start_rename(&mut self) {
        let Some((_, path, position)) = self.caret_params() else {
            return;
        };
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return;
        };
        let word = aide_text::movement::word_range_at(document.rope(), view.selections.primary().head);
        let mut popup = Popup::new(PopupMode::Rename);
        popup.query = TextField::selected(document.rope().slice(word).to_string());
        self.lsp.rename_at = Some((path, position));
        self.popup = Some(popup);
        self.focus = Focus::Popup;
    }

    /// Sends the rename typed into the prompt. With `looks_first` what it
    /// changes is listed before it is made.
    pub(crate) fn finish_rename(&mut self, new_name: &str, looks_first: bool) {
        let Some((path, position)) = self.lsp.rename_at.take() else {
            return;
        };
        let Some((index, offset)) = self.editors.find_path(&path).and_then(|index| Some((index, position.to_offset(self.editors.document(index)?.rope()))))
        else {
            return;
        };
        let title = self.rename_title(index, offset, new_name);

        match self.lsp_request(index, Request::Rename, aide_lsp::rename(&path, position, new_name), false) {
            Some((_, request)) => self.rename_asked(request, title, looks_first),
            None => self.no_answer(),
        }
    }

    /// Handles an answer to a request the user made in the editor.
    pub(crate) fn assist_event(&mut self, event: LspEvent) {
        match event {
            LspEvent::Completions { pending, items, incomplete } => self.show_completions(&pending, items, incomplete),
            LspEvent::Resolved { pending, edits } => self.import_resolved(&pending, edits),
            LspEvent::Hover { pending, text } => {
                if !self.hover_answered(&pending, text.clone()) {
                    self.show_hover(text);
                }
            }
            LspEvent::Locations { pending, locations } => self.show_locations(&pending, &locations),
            LspEvent::Symbols { pending, symbols } if pending.request == Request::WorkspaceSymbols => self.show_workspace_symbols(symbols),
            LspEvent::Symbols { symbols, .. } => self.show_symbols(symbols),
            LspEvent::Actions { pending, actions } if pending.request == Request::OrganizeImports => self.imports_organized(&pending, actions),
            LspEvent::Actions { pending, actions } => self.show_code_actions(&pending.path, actions),
            LspEvent::Signature { info, .. } => self.show_signature(info),
            LspEvent::ApplyEdit { files } => {
                let done = self.change_files("Changed as the language server asked", files.into_iter().map(Order::new).collect());
                self.status_of(done);
            }
            LspEvent::Edits { pending, files } => {
                let done = self.server_edits_came(&pending, files);
                self.status_of(done);
            }
            _ => {}
        }
    }

    fn show_completions(&mut self, pending: &Pending, mut items: Vec<CompletionItem>, incomplete: bool) {
        if !self.takes_completions(pending.id) {
            return;
        }

        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return;
        };

        if document.path.as_deref() != Some(pending.path.as_str()) || self.focus != Focus::Editor {
            return;
        }

        let caret = view.selections.primary().head;
        let anchor = word_start(document.rope(), caret);
        let prefix = document.rope().slice(anchor..caret).to_string();

        // A snippet makes no sense as a member of something.
        if !matches!(anchor.checked_sub(1).and_then(|before| document.rope().char_at(before)), Some('.' | ':' | '>')) {
            items.extend(self.snippet_completions());
        }

        let shown = filter_items(&items, &prefix);
        // A longer list for the same word keeps the row the user moved to.
        let kept = self.lsp.completion.as_ref().filter(|open| open.selected > 0).and_then(Completion::chosen);
        let selected = kept.and_then(|kept| shown.iter().position(|at| items[*at].label == kept.label)).unwrap_or(0);
        self.lsp.completion = (!shown.is_empty()).then(|| Completion { path: pending.path.clone(), items, shown, selected, anchor });
        self.completions_shown(anchor, incomplete);
    }

    /// Re-filters the open completion list after the text changed, or asks
    /// for completions when typing starts a word or hits a trigger character.
    pub(crate) fn completion_after_edit(&mut self, typed: Option<&str>) {
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return;
        };
        let caret = view.selections.primary().head;
        let rope = document.rope();
        let language = document.language.clone().unwrap_or_default();
        let anchor = word_start(rope, caret);
        let prefix = rope.slice(anchor..caret).to_string();
        let is_trigger = typed.is_some_and(|text| self.lsp.trigger_characters(&language).iter().any(|trigger| trigger == text));

        let single = view.selections.len() == 1;

        // The word ended: an answer still on its way is for nothing.
        if prefix.is_empty() && !is_trigger {
            self.close_completion();
        }

        if let Some(completion) = &mut self.lsp.completion {
            let shown = if completion.anchor == anchor { filter_items(&completion.items, &prefix) } else { Vec::new() };

            if shown.is_empty() {
                self.lsp.completion = None;
            } else {
                completion.shown = shown;
                completion.selected = 0;
            }
        }

        let starts_word = typed.is_some() && prefix.chars().count() == 1;
        let longer = typed.is_some() && !prefix.is_empty() && self.needs_longer_list(anchor);
        let ready = self.lsp.is_ready(&language);

        if single && ready && (is_trigger || longer || (starts_word && self.lsp.completion.is_none())) {
            self.request_completion();
        } else if single && !ready && typed.is_some() {
            self.words_after_edit(&prefix);
        }

        self.ask_for_import();
    }

    /// Keys the completion list takes before the keymap sees them.
    pub(crate) fn completion_key(&mut self, press: &KeyPress) -> bool {
        let Some(completion) = &mut self.lsp.completion else {
            return false;
        };
        let last = completion.shown.len().saturating_sub(1);

        match press.key {
            Key::Escape => drop(self.close_completion()),
            Key::Up => completion.selected = completion.selected.saturating_sub(1),
            Key::Down => completion.selected = (completion.selected + 1).min(last),
            Key::PageUp => completion.selected = completion.selected.saturating_sub(COMPLETION_ROWS),
            Key::PageDown => completion.selected = (completion.selected + COMPLETION_ROWS).min(last),
            Key::Enter | Key::Tab if !press.modifiers.is_command() => self.accept_completion(),
            _ => return false,
        }

        self.ask_for_import();
        true
    }

    /// Replaces the typed prefix with the selected completion.
    pub(crate) fn accept_completion(&mut self) {
        let Some(completion) = self.close_completion() else {
            return;
        };
        let (Some(item), Some(index)) = (completion.chosen(), self.editors.active) else {
            return;
        };
        let Some(caret) = self.editors.active_view().map(|view| view.selections.primary().head) else {
            return;
        };
        let text = item.edit.as_ref().map_or(item.insert_text.clone(), |edit| edit.text.clone());
        let anchor = completion.anchor.min(caret);
        let start = self.editors.active_document().map_or(anchor, |document| crate::complete::replaced_from(item, document.rope(), (anchor, caret)));

        match item.inserts {
            Inserts::Snippet => {
                let done = self.insert_snippet(&item.label, caret - anchor);
                return self.status_of(done);
            }
            Inserts::Template => {
                let imports = self.import_edits(index, &completion, start);

                if !imports.is_empty() {
                    let done = self.apply_edits_to_tab(index, imports).map(|_| ()).map_err(|error| error.to_string());
                    self.status_of(done);
                }

                return self.insert_template(&text, caret - start);
            }
            Inserts::Text => {}
        }

        let call = self.editors.active_document().and_then(|document| {
            let rope = document.rope();
            let before = rope.slice(rope.line_start(rope.offset_to_point(start).line)..start).to_string();
            crate::complete::call_of(item, &before, rope.char_at(caret))
        });

        let mut edits = self.import_edits(index, &completion, start);
        edits.push(Edit::new(start, caret, text));

        match self.apply_edits_to_tab(index, edits) {
            Ok(_) => self.edit(EditorAction::CollapseSelections),
            Err(error) => return self.set_status(error.to_string()),
        };

        if let Some(call) = call {
            self.complete_call(call);
        }
    }

    fn show_hover(&mut self, text: Option<String>) {
        let offset = self.editors.active_view().map(|view| view.selections.primary().head);

        match text.zip(offset) {
            Some((text, offset)) => self.lsp.hover = Some(HoverInfo { text, offset }),
            None => self.set_status("No documentation found"),
        }
    }

    fn show_locations(&mut self, pending: &Pending, locations: &[LspLocation]) {
        match (pending.request, locations) {
            (_, []) => self.set_status("Nothing found"),
            (Request::Definition | Request::Implementation | Request::TypeDefinition, [only]) => {
                let found = self.location_of(only);
                let location = if pending.request == Request::Definition { self.past_declaration(found) } else { found };

                if let Err(error) = self.open_location(&location) {
                    self.set_status(error.to_string());
                }
            }
            (Request::Implementation, _) => self.show_usages(locations, "implementation"),
            _ => self.show_usages(locations, "usage"),
        }
    }

    fn show_usages(&mut self, locations: &[LspLocation], what: &str) {
        let fs = self.services.fs.clone();
        let mut texts: std::collections::BTreeMap<String, Rope> = std::collections::BTreeMap::new();
        let mut usages = Vec::with_capacity(locations.len());

        for found in locations {
            if !texts.contains_key(&found.path) {
                let rope = self.rope_of(&found.path).cloned().or_else(|| fs.read_to_string(&found.path).ok().map(|text| Rope::from_str(&text)));
                texts.insert(found.path.clone(), rope.unwrap_or_default());
            }

            let rope = &texts[&found.path];
            let location = crate::lsp::to_location(&found.path, found.range.start, Some(rope));
            let text = if found.range.start.line < rope.line_count() { rope.line_text(found.range.start.line).trim().to_string() } else { String::new() };
            usages.push(Usage { location, text });
        }

        self.set_status(crate::util::count_of(usages.len(), what, "s"));
        self.list_usages(usages);
    }

    /// Shows places in the Usages tool window.
    pub(crate) fn list_usages(&mut self, usages: Vec<Usage>) {
        self.lsp.usages = usages;
        self.lsp.calls = None;
        self.lsp.refactor.preview = None;
        self.panels.remove("usages");
        self.show_panel("usages");
    }

    fn show_symbols(&mut self, symbols: Vec<SymbolInfo>) {
        self.lsp.symbols = symbols;
        crate::commands::open_popup(self, PopupMode::Symbols);
    }

    /// Popup rows for the File Structure popup.
    pub(crate) fn symbol_items(&self, query: &str) -> Vec<PopupItem> {
        let matches = |symbol: &&SymbolInfo| query.is_empty() || aide_workspace::fuzzy_score(query, &symbol.name).is_some();

        self.lsp
            .symbols
            .iter()
            .filter(matches)
            .map(|symbol| PopupItem {
                label: format!("{}{}", "  ".repeat(symbol.depth), symbol.name),
                detail: if symbol.detail.is_empty() { symbol.kind.to_string() } else { format!("{}  {}", symbol.detail, symbol.kind) },
                action: PopupAction::Jump(self.location_of(&symbol.location)),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> CompletionItem {
        CompletionItem {
            inserts: Inserts::Text,
            label: label.into(),
            detail: String::new(),
            kind: "function",
            insert_text: label.into(),
            edit: None,
            sort_text: label.into(),
            filter_text: label.into(),
            extra_edits: Vec::new(),
            resolve: None,
        }
    }

    #[test]
    fn filters_prefix_matches_before_subsequences() {
        let items = [item("sprintf"), item("printf"), item("puts"), item("fprintf")];
        let shown: Vec<&str> = filter_items(&items, "pr").into_iter().map(|index| items[index].label.as_str()).collect();
        assert_eq!(shown, ["printf", "fprintf", "sprintf"]);
        let named = |prefix: &str| filter_items(&items, prefix).into_iter().map(|index| items[index].label.as_str()).collect::<Vec<_>>();
        assert_eq!(named("pf"), ["printf"], "letters in order count only from the first letter of the name");
        assert_eq!(named("ut"), ["puts"], "a part of the name counts anywhere");
        assert_eq!(filter_items(&items, "").len(), 4);
        assert!(filter_items(&items, "zz").is_empty());
    }

    #[test]
    fn finds_the_start_of_the_word_before_the_caret() {
        let rope = Rope::from_str("x = foo_bar.ba");
        assert_eq!(word_start(&rope, 14), 12);
        assert_eq!(word_start(&rope, 11), 4);
        assert_eq!(word_start(&rope, 12), 12);
    }
}
