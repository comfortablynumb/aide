//! The blocks around what the editor shows: their first lines pinned at
//! the top of the text (sticky scroll), and the bar with the path of the
//! file and the blocks around the caret (breadcrumbs).

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use crate::run::Location;
use crate::tabs::DocId;
use aide_editor::{Document, Outline, RowAt, Scope, View, MOST_PINNED, SCROLL_MARGIN};
use aide_text::{RopeExt, Selection, SelectionSet};

/// The height of the breadcrumb bar.
pub(crate) const BAR_HEIGHT: f32 = 24.0;

/// What a pane showed when its scopes were looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    top: RowAt,
    rows: usize,
    hidden: usize,
    caret: usize,
    /// Whether lines are kept at the top.
    sticky: bool,
}

/// The scopes of one editor pane, found again only when its text, its
/// scroll position or its caret line changed.
#[derive(Debug, Default)]
pub struct PaneScopes {
    /// The document, the version of its text and that of its tree.
    version: Option<(DocId, u64, u64)>,
    place: Option<Place>,
    outline: Outline,
    /// Those whose first lines are kept at the top.
    pub pinned: Vec<Scope>,
    /// Those around the caret, the outermost first.
    pub around: Vec<Scope>,
}

impl PaneScopes {
    fn update(&mut self, doc: DocId, document: &Document, view: &View) {
        let version = Some((doc, document.buffer().version(), document.syntax_version()));
        let caret = document.rope().offset_to_point(view.selections.primary().head).line;
        let place = Some(Place { top: view.top(), rows: view.visible_lines, hidden: view.folds.hidden(), caret, sticky: document.settings.sticky_scroll });

        if self.version != version {
            self.outline = Outline::new(document);
        } else if self.place == place {
            return;
        }

        (self.version, self.place) = (version, place);
        self.pinned = if document.settings.sticky_scroll { self.outline.pinned(document, view) } else { Vec::new() };
        self.around = self.outline.around(document, caret);
    }
}

/// The scopes of both panes, and those the breadcrumb list offers.
#[derive(Debug, Default)]
pub struct Outlines {
    pub active: PaneScopes,
    pub other: PaneScopes,
    listed: Vec<Scope>,
}

impl Ide {
    /// Whether the active tab has the breadcrumb bar over it.
    pub(crate) fn has_breadcrumbs(&self) -> bool {
        let shown = self.editors.active_document().is_some_and(|document| document.settings.breadcrumbs);
        shown && !self.editors_covered() && self.merge_shown().is_none()
    }

    /// Finds the scopes of the panes, after their size is known.
    pub(crate) fn sync_outlines(&mut self) {
        let editors = &mut self.editors;
        let panes = [(editors.active, &mut editors.outlines.active), (editors.split.map(|split| split.other), &mut editors.outlines.other)];

        for (tab, scopes) in panes {
            let Some(tab) = tab.and_then(|index| editors.tabs.get_mut(index)) else {
                *scopes = PaneScopes::default();
                continue;
            };
            let Some(document) = editors.documents.get(&tab.doc) else {
                continue;
            };
            let pins = document.settings.sticky_scroll && Outline::covers(document);
            tab.view.top_margin = if pins { MOST_PINNED.min(tab.view.visible_lines / 3) + 1 } else { SCROLL_MARGIN };
            scopes.update(tab.doc, document, &tab.view);
        }
    }

    /// Goes to the pinned line number `index`, which then is where it was
    /// pinned.
    pub(crate) fn click_pinned(&mut self, index: usize) {
        let Some(line) = self.editors.outlines.active.pinned.get(index).map(|scope| scope.line) else {
            return;
        };
        self.leave_place();
        self.focus = crate::ide::Focus::Editor;

        if let Some((document, view)) = self.editors.active_pair_mut() {
            let rope = document.rope();
            let text = rope.line_prefix(line, 1000);
            let indent = text.chars().take_while(|letter| letter.is_whitespace()).count();
            view.selections = SelectionSet::single(Selection::cursor(rope.line_start(line) + indent));
            view.scroll_to(line.saturating_sub(index), rope);
        }
    }

    /// The folders of the active file inside the project, and its name.
    pub(crate) fn breadcrumb_path(&self) -> (Vec<String>, String) {
        let Some(path) = self.editors.active_document().and_then(|document| document.path.clone()) else {
            return (Vec::new(), self.editors.active.map_or(String::new(), |index| self.editors.title(index)));
        };
        let root = self.workspace.as_ref().map_or("", |workspace| workspace.root.as_str());
        let mut parts: Vec<String> = aide_workspace::relative_to(&path, root).split('/').filter(|part| !part.is_empty()).map(str::to_string).collect();
        let name = parts.pop().unwrap_or_default();
        (parts, name)
    }

    /// Lists the scopes beside crumb `index`, or the outermost ones for
    /// the crumb of the file (`None`), to go to one of them.
    pub(crate) fn open_crumb(&mut self, index: Option<usize>) {
        let scopes = &self.editors.outlines.active;
        let Some(document) = self.editors.active_document() else {
            return;
        };
        let current = index.and_then(|index| scopes.around.get(index));
        let parent = index.and_then(|index| index.checked_sub(1)).and_then(|index| scopes.around.get(index));
        let listed = scopes.outline.inside(document, parent);
        let selected = listed.iter().position(|scope| current.is_some_and(|current| current.line == scope.line)).unwrap_or(0);

        if listed.is_empty() {
            return self.set_status("Nothing with a name was found in this file");
        }

        self.editors.outlines.listed = listed;
        crate::commands::open_popup(self, PopupMode::Crumbs);

        if let Some(popup) = &mut self.popup {
            popup.selected = selected;
        }
    }

    /// The same for the innermost scope around the caret, for the
    /// keyboard.
    pub fn show_breadcrumbs(&mut self) -> Result<(), String> {
        if self.editors.active_document().is_none() || self.editors_covered() {
            return Err("no file is shown".to_string());
        }

        self.sync_outlines();
        self.open_crumb(self.editors.outlines.active.around.len().checked_sub(1));
        Ok(())
    }

    pub(crate) fn crumb_items(&self, query: &str) -> Vec<PopupItem> {
        let Some(path) = self.editors.active_document().and_then(|document| document.path.clone()) else {
            return Vec::new();
        };
        let item = |scope: &Scope| PopupItem {
            label: scope.label.clone(),
            detail: format!("{}, line {}", scope.kind, scope.line + 1),
            action: PopupAction::Jump(Location { path: path.clone(), line: scope.line + 1, column: 1 }),
        };
        let wanted = query.to_lowercase();
        self.editors.outlines.listed.iter().filter(|scope| scope.label.to_lowercase().contains(&wanted)).map(item).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use crate::target::Target;
    use aide_ui::{InputEvent, Modifiers, MouseButton, Point, Rect};
    use aide_workspace::MemoryFs;
    use serde_json::Value;

    fn ide() -> Ide {
        let body = "        step();\n".repeat(100);
        let code = format!("mod outer {{\n    fn first() {{\n{body}    }}\n\n    fn second() {{\n{body}    }}\n}}\n");
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/src/a.rs", &code)));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/src/a.rs").unwrap();
        ide.paint();
        ide
    }

    fn scroll(ide: &mut Ide, line: usize) {
        let (document, view) = ide.editors.active_pair_mut().unwrap();
        view.scroll_to(line, document.rope());
        ide.paint();
    }

    fn place_of(ide: &Ide, target: &Target) -> Option<Rect> {
        ide.scene.hits.iter().find(|hit| hit.target == *target).map(|hit| hit.rect)
    }

    fn click(ide: &mut Ide, target: &Target) {
        let row = place_of(ide, target).unwrap();
        let position = Point::new(row.x + row.w / 2.0, row.y + row.h / 2.0);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        ide.handle_input(InputEvent::MouseUp { position, button: MouseButton::Left });
        ide.paint();
    }

    fn crumbs(ide: &Ide) -> Vec<String> {
        ide.scene.nodes.iter().filter(|node| node.role == "breadcrumb").map(|node| node.label.clone()).collect()
    }

    #[test]
    fn the_headers_of_the_blocks_in_view_stay_at_the_top_and_lead_to_them() {
        let mut ide = ide();
        assert!(place_of(&ide, &Target::Pinned(0)).is_none());
        scroll(&mut ide, 40);
        let text = ide.geometry.editor_text;
        assert_eq!(place_of(&ide, &Target::Pinned(1)).map(|row| row.y), Some(text.y + ide.metrics.line));
        click(&mut ide, &Target::Pinned(1));
        assert_eq!((ide.caret_line(), ide.editors.active_view().unwrap().scroll_line), (1, 0));
        scroll(&mut ide, 40);
        ide.change_pref(crate::prefs::Pref::StickyScroll, true).unwrap();
        ide.paint();
        assert!(place_of(&ide, &Target::Pinned(0)).is_none(), "a setting turns it off");
    }

    #[test]
    fn a_selection_shows_on_the_pinned_lines_too() {
        let mut ide = ide();
        scroll(&mut ide, 40);
        let selected = |ide: &Ide| {
            let color = ide.theme.selection;
            let mut rows: Vec<f32> = ide.scene.rects.iter().filter(|quad| quad.color == color).map(|quad| quad.rect.y).collect();
            rows.dedup();
            rows
        };
        assert!(selected(&ide).is_empty());
        ide.edit(aide_editor::EditorAction::SelectAll);
        scroll(&mut ide, 40);
        let (rows, text) = (selected(&ide), ide.geometry.editor_text);

        for index in 0..5 {
            assert!(rows.iter().filter(|y| **y == text.y + index as f32 * ide.metrics.line).count() >= 1, "row {index} of {rows:?}");
        }

        let pinned = place_of(&ide, &Target::Pinned(0)).unwrap();
        let over = |quad: &&aide_ui::DrawRect| quad.rect.y == pinned.y && quad.layer == aide_ui::Layer::Pinned && quad.color == ide.theme.selection;
        assert_eq!(ide.scene.rects.iter().filter(over).count(), 1, "drawn over the background of the pinned line");
    }

    #[test]
    fn the_caret_is_never_left_under_the_pinned_lines() {
        let mut ide = ide();
        ide.caret_to_line(60);
        ide.paint();

        for _ in 0..40 {
            ide.run_command("editor.up", Value::Null).unwrap();
            ide.paint();
            let above = ide.caret_line() - ide.editors.active_view().unwrap().scroll_line;
            assert!(above >= ide.editors.outlines.active.pinned.len(), "line {}", ide.caret_line());
        }
    }

    #[test]
    fn the_bar_names_the_file_and_the_blocks_around_the_caret() {
        let mut ide = ide();
        ide.caret_to_line(110);
        ide.paint();
        assert_eq!(crumbs(&ide), ["a.rs", "outer", "second"]);
        click(&mut ide, &Target::Crumb(Some(1)));
        let popup = ide.popup.as_ref().unwrap();
        let labels: Vec<&str> = popup.items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!((labels, popup.selected), (vec!["first", "second"], 1));
        ide.popup.as_mut().unwrap().selected = 0;
        ide.choose_popup_item();
        assert_eq!(ide.caret_line(), 1);
        ide.paint();
        assert_eq!(crumbs(&ide), ["a.rs", "outer", "first"]);
        ide.run_command("nav.show_breadcrumbs", Value::Null).unwrap();
        assert_eq!(ide.popup.as_ref().map(|popup| popup.items.len()), Some(2));
        ide.close_popup();
        ide.change_pref(crate::prefs::Pref::Breadcrumbs, true).unwrap();
        let before = ide.geometry.editor_text.y;
        ide.paint();
        assert!(crumbs(&ide).is_empty() && ide.geometry.editor_text.y == before - BAR_HEIGHT);
    }
}
