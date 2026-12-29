//! The rendered view on screen: in place of the text or beside it, how
//! far it is scrolled, and what it was laid out from.

use super::layout::{lay_out, Laid, Page};
use super::parse_lines;
use super::shots::Shots;
use crate::ide::{Focus, Ide};
use crate::place_selection::PlaceSelection;
use crate::tabs::DocId;
use aide_ui::Rect;
use std::cell::Cell;
use std::collections::BTreeMap;

pub(crate) const MARGIN: f32 = 28.0;
/// The text is kept to a width that reads well.
pub(crate) const MAX_WIDTH: f32 = 860.0;

/// How a Markdown file is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkdownView {
    #[default]
    Text,
    Rendered,
    /// The text with the rendered view at its right.
    Both,
}

/// What the view was laid out from.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Source {
    doc: DocId,
    version: u64,
    width: f32,
    sizes: u64,
}

/// The rendered views: which documents show one, and how far each is
/// scrolled.
#[derive(Debug, Default)]
pub struct Previews {
    views: BTreeMap<DocId, MarkdownView>,
    pub scroll: BTreeMap<DocId, f32>,
    /// How far the view drawn last can be scrolled.
    pub max_scroll: Cell<f32>,
    /// The view on screen; there is none while no file shows one.
    pub(crate) laid: Option<Laid>,
    source: Option<Source>,
    pub(crate) shots: Shots,
    /// A heading to go to once the view is laid out.
    pub(crate) go_to: Option<String>,
    /// The line at the top of the text beside the view, which it follows.
    followed: Option<(DocId, usize)>,
    /// What is selected in the view; there is one, maybe empty, once the
    /// view was clicked.
    pub(crate) selection: Option<PlaceSelection>,
    /// The link the mouse button is held on.
    pub(super) pressed_link: Option<usize>,
}

impl Previews {
    fn close(&mut self) {
        (self.laid, self.source, self.followed, self.selection) = (None, None, None, None);
        self.shots.clear();
    }
}

impl Ide {
    /// The active document, when it is a Markdown file.
    fn active_markdown(&self) -> Option<DocId> {
        let tab = self.editors.tabs.get(self.editors.active?)?;
        let path = self.editors.document(self.editors.active?)?.path.as_deref()?;
        aide_workspace::is_markdown(path).then_some(tab.doc)
    }

    /// Whether the active tab is a Markdown file, which has the buttons
    /// that choose between its text and its rendered view.
    pub(crate) fn has_markdown_view(&self) -> bool {
        self.active_markdown().is_some()
    }

    /// How the active file is shown.
    pub fn markdown_view(&self) -> MarkdownView {
        self.active_markdown().and_then(|doc| self.editors.previews.views.get(&doc).copied()).unwrap_or_default()
    }

    /// The document whose rendered view is on screen, alone or beside its
    /// text.
    fn markdown_shown(&self) -> Option<DocId> {
        self.active_markdown().filter(|_| self.markdown_view() != MarkdownView::Text && !self.editors_covered())
    }

    /// The document whose rendered view is on screen in place of its text.
    pub(crate) fn markdown_previewed(&self) -> Option<DocId> {
        self.markdown_shown().filter(|_| self.markdown_view() == MarkdownView::Rendered)
    }

    /// Shows the active Markdown file as text, rendered, or both.
    pub fn show_markdown(&mut self, view: MarkdownView) -> Result<(), String> {
        let doc = self.active_markdown().ok_or("the active file is not a Markdown file")?;
        self.editors.previews.views.insert(doc, view);
        self.editors.previews.followed = None;
        self.dismiss_assist();
        self.set_status(match view {
            MarkdownView::Text => "Showing the text",
            MarkdownView::Rendered => "Rendered view (Escape or the Source button returns to the text)",
            MarkdownView::Both => "The rendered view follows the text at its left",
        });
        self.request_redraw();
        Ok(())
    }

    /// Switches the active Markdown file between text and rendered view.
    pub fn toggle_markdown_preview(&mut self) -> Result<bool, String> {
        let shown = self.markdown_view() != MarkdownView::Rendered;
        self.show_markdown(if shown { MarkdownView::Rendered } else { MarkdownView::Text }).map(|()| shown)
    }

    /// Shows the rendered view beside the text, or only the text again.
    pub fn toggle_markdown_beside(&mut self) -> Result<bool, String> {
        let shown = self.markdown_view() != MarkdownView::Both;
        self.show_markdown(if shown { MarkdownView::Both } else { MarkdownView::Text }).map(|()| shown)
    }

    /// Divides the room of the editor: what is left for the text, and
    /// where the rendered view goes.
    pub(crate) fn split_markdown(&self, area: Rect) -> (Rect, Option<Rect>) {
        if self.markdown_shown().is_none() {
            return (area, None);
        }

        if self.markdown_previewed().is_some() {
            return (area, Some(area));
        }

        let half = (area.w / 2.0).floor();
        (Rect::new(area.x, area.y, half, area.h), Some(Rect::new(area.x + half + 1.0, area.y, area.w - half - 1.0, area.h)))
    }

    /// Lays the rendered view out, when one is shown and something of it
    /// changed.
    pub(crate) fn layout_markdown(&mut self) {
        let Some((doc, area)) = self.markdown_shown().zip(self.geometry.markdown) else {
            return self.editors.previews.close();
        };
        self.drain_shots();
        self.lay_markdown_out(doc, area);
        let height = self.editors.previews.laid.as_ref().map_or(0.0, |laid| laid.height) + MARGIN * 2.0;
        let max_scroll = (height - area.h).max(0.0);
        self.editors.previews.max_scroll.set(max_scroll);
        self.follow_text(doc);
        self.arrive_at_heading(doc);
        let scroll = self.editors.previews.scroll.entry(doc).or_default();
        *scroll = scroll.clamp(0.0, max_scroll);
        // The images on the pages before and after are read ahead.
        let near = *scroll - area.h..*scroll + area.h * 2.0;
        self.sync_shots(near);
    }

    fn lay_markdown_out(&mut self, doc: DocId, area: Rect) {
        let Some(document) = self.editors.documents.get(&doc) else {
            return;
        };
        let width = (area.w - MARGIN * 2.0).clamp(120.0, MAX_WIDTH);
        let source = Source { doc, version: document.buffer().version(), width, sizes: self.editors.previews.shots.sizes };

        if self.editors.previews.source == Some(source) {
            return;
        }

        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str());
        let path = document.path.as_deref().unwrap_or_default();
        let page = Page { measurer: self.measurer.as_ref(), shots: &self.editors.previews.shots, width, path, root };
        let laid = lay_out(&parse_lines(&document.rope().to_string()), &page);
        let previews = &mut self.editors.previews;
        let before = previews.laid.replace(laid).filter(|_| previews.source.is_some_and(|known| known.doc == doc));
        previews.source = Some(source);
        // It named lines that are laid out anew.
        previews.selection = None;

        // What was read stays where it is when something above it grew.
        if let (Some(before), Some(laid), Some(scroll)) = (before, &previews.laid, previews.scroll.get_mut(&doc)) {
            if *scroll > 0.0 {
                *scroll = laid.y_of(before.line_at(*scroll));
            }
        }
    }

    /// Beside its text the view shows what the text was scrolled to.
    fn follow_text(&mut self, doc: DocId) {
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()).filter(|_| self.markdown_view() == MarkdownView::Both)
        else {
            return;
        };
        let (top, lines) = (view.top().line, document.rope().len_lines());
        let at_end = top > 0 && top + view.visible_lines >= lines;

        if self.editors.previews.followed.replace((doc, top)) == Some((doc, top)) {
            return;
        }

        let previews = &mut self.editors.previews;
        let y = previews.laid.as_ref().map_or(0.0, |laid| laid.y_of(top as f32));
        previews.scroll.insert(doc, if at_end { previews.max_scroll.get() } else { y });
    }

    fn arrive_at_heading(&mut self, doc: DocId) {
        let previews = &mut self.editors.previews;

        if let Some(y) = previews.go_to.take().and_then(|name| previews.laid.as_ref()?.heading(&name)) {
            previews.scroll.insert(doc, y);
        }
    }

    /// How far the rendered view on screen is scrolled.
    pub(crate) fn markdown_scroll(&self) -> f32 {
        self.markdown_shown().and_then(|doc| self.editors.previews.scroll.get(&doc).copied()).unwrap_or(0.0).round()
    }

    /// Scrolls the rendered view by `pixels`.
    pub(crate) fn scroll_markdown(&mut self, pixels: f32) {
        if let Some(doc) = self.markdown_shown() {
            let scroll = self.editors.previews.scroll.entry(doc).or_default();
            *scroll = (*scroll + pixels).clamp(0.0, self.editors.previews.max_scroll.get());
            self.request_redraw();
        }
    }

    /// Keys of the rendered view, which has no caret: they scroll it,
    /// and Escape returns to the text. Typing does nothing there.
    pub(crate) fn markdown_key(&mut self, press: &aide_ui::KeyPress) -> bool {
        use aide_ui::Key;

        if self.markdown_previewed().is_none() || self.focus != Focus::Editor {
            return false;
        }

        let (line, page) = (40.0, self.geometry.editor_area.h * 0.9);

        match press.key {
            Key::Escape if self.has_markdown_selection() => self.editors.previews.selection = None,
            Key::Escape => drop(self.toggle_markdown_preview()),
            Key::Up => self.scroll_markdown(-line),
            Key::Down => self.scroll_markdown(line),
            Key::PageUp => self.scroll_markdown(-page),
            Key::PageDown | Key::Space => self.scroll_markdown(page),
            Key::Home => self.scroll_markdown(f32::MIN),
            Key::End => self.scroll_markdown(f32::MAX),
            // Shortcuts still work; plain typing has nowhere to go.
            _ => return !press.modifiers.is_command() && !matches!(press.key, Key::F(_)),
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use crate::target::Target;
    use aide_ui::Point;
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide(text: &str) -> (Ide, Arc<TestSystem>) {
        let fs = MemoryFs::new().with_file("/w/a.md", text).with_file("/w/docs/b.md", &format!("{}\n\n# Far Down\n\nend\n", "word\n\n".repeat(200)));
        let fs = fs.with_file("/w/pic.png", "2000x1000").with_file("/w/src/x.rs", "one\ntwo\nthree\n");
        let system = Arc::new(TestSystem::default());
        let mut services = test_services(fs);
        services.system = system.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.md").unwrap();
        (ide, system)
    }

    fn click_link(ide: &mut Ide, label: &str) {
        ide.paint();
        let node = ide.scene.nodes.iter().find(|node| node.role == "link" && node.label.trim() == label).unwrap_or_else(|| panic!("no link {label}"));
        let at = Point::new(node.rect.x + 2.0, node.rect.y + 4.0);
        assert!(matches!(ide.target_at(at), Some(Target::MarkdownLink(_))));
        let index = match ide.target_at(at) {
            Some(Target::MarkdownLink(index)) => index,
            _ => unreachable!(),
        };
        ide.click_markdown_link(index);
    }

    #[test]
    fn links_lead_to_pages_files_lines_and_headings() {
        let (mut ide, system) = ide("[web](https://example.com/x) [code](src/x.rs#L2) [far](docs/b.md#far-down) [bad](javascript:x) [gone](no.md)");
        ide.toggle_markdown_preview().unwrap();
        click_link(&mut ide, "web");
        assert_eq!(system.opened.lock().unwrap().as_slice(), ["https://example.com/x"]);
        click_link(&mut ide, "bad");
        assert!(ide.status.contains("does not open") && system.opened.lock().unwrap().len() == 1);
        click_link(&mut ide, "gone");
        assert_eq!(ide.status, "there is no /w/no.md");
        click_link(&mut ide, "far");
        assert_eq!(ide.markdown_view(), MarkdownView::Rendered, "read as the page before");
        ide.paint();
        let doc = ide.markdown_shown().unwrap();
        assert!(ide.editors.previews.scroll[&doc] > 1000.0);
        ide.open_file("/w/a.md").unwrap();
        click_link(&mut ide, "code");
        let (document, view) = ide.editors.active_document().zip(ide.editors.active_view()).unwrap();
        assert_eq!((document.path.as_deref(), document.rope().char_to_line(view.selections.primary().head)), (Some("/w/src/x.rs"), 1));
    }

    #[test]
    fn an_image_is_drawn_no_wider_than_the_text_and_let_go_of_later() {
        let (mut ide, _) = ide(&format!("![A picture](pic.png)\n\n{}", "word\n\n".repeat(300)));
        ide.toggle_markdown_preview().unwrap();
        ide.paint();
        ide.paint();
        let place = ide.scene.pictures[0].rect;
        assert!(place.w <= MAX_WIDTH && (place.w / place.h - 2.0).abs() < 0.02, "{place:?}");
        assert!(ide.scene.pictures[0].picture.width <= 1280, "kept no larger than it is needed");
        ide.scroll_markdown(f32::MAX);
        ide.paint();
        assert!(ide.editors.previews.shots.picture("/w/pic.png").is_none() && ide.scene.pictures.is_empty());
        ide.toggle_markdown_preview().unwrap();
        ide.paint();
        assert!(ide.editors.previews.laid.is_none(), "nothing is kept for a view that is not shown");
    }

    #[test]
    fn beside_the_text_the_view_follows_it() {
        let (mut ide, _) = ide(&"# Part\n\nword\n\n".repeat(200));
        assert!(ide.toggle_markdown_beside().unwrap());
        ide.paint();
        let (text, view) = (ide.geometry.editor_area, ide.geometry.markdown.unwrap());
        assert!(text.right() < view.x && ide.scene.nodes.iter().any(|node| node.role == "editor"));
        ide.edit(aide_editor::EditorAction::Insert("New ".into()));
        ide.paint();
        assert!(ide.scene.texts.iter().any(|text| text.font == aide_ui::Font::Ui && text.spans[0].text.starts_with("New")), "typing goes to the text");
        let doc = ide.markdown_shown().unwrap();
        let (document, pane) = ide.editors.active_pair_mut().unwrap();
        pane.scroll_by(80, document.rope());
        ide.paint();
        let laid = ide.editors.previews.laid.as_ref().unwrap();
        assert!((ide.editors.previews.scroll[&doc] - laid.y_of(80.0)).abs() < 1.0);
        ide.scroll_markdown(100.0);
        let moved = ide.editors.previews.scroll[&doc];
        ide.paint();
        assert_eq!(ide.editors.previews.scroll[&doc], moved, "it can be scrolled alone");
        assert!(!ide.toggle_markdown_beside().unwrap());
        ide.paint();
        assert!(ide.geometry.markdown.is_none());
    }
}
