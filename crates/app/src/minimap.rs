//! The minimap: the shape of the file in small beside its scroll bar.
//! It is one small picture, drawn anew only when the file or the part it
//! shows changes; lines that stay in it are copied.

use crate::ide::Ide;
use crate::prefs::Pref;
use crate::tabs::DocId;
use crate::target::Target;
use aide_editor::{display_line_prefix, Document, Folds};
use aide_text::RopeExt;
use aide_ui::{Picture, Point, Rect, Theme};
use std::sync::Arc;

/// Its width; each character is one pixel wide.
pub(crate) const WIDTH: f32 = 96.0;
/// Narrower editors have none.
const LEAST_EDITOR: f32 = 560.0;
/// Pixels from line to line, of which the last one stays empty.
const PITCH: usize = 3;
const INK_ROWS: usize = 2;
const INK: u8 = 150;
const ROW_BYTES: usize = WIDTH as usize * 4;
/// While somebody types it waits for this long a pause.
const SETTLE_MS: u64 = 300;

/// How the lines of a file are spread over the minimap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spread {
    /// The first row of the file in the minimap, and how many.
    pub first: usize,
    pub count: usize,
    /// The part of it that the editor shows.
    pub slider: Rect,
    /// How far the slider can go, for how many rows.
    travel: f32,
    last_top: usize,
}

/// Spreads `rows` over `strip`, when the editor shows `visible` of them
/// from `top` on. A long file goes through the minimap as it is scrolled.
pub(crate) fn spread(strip: Rect, (top, visible, rows): (usize, usize, usize)) -> Spread {
    let pitch = PITCH as f32;
    let room = (strip.h / pitch).floor() as usize;
    let last_top = rows.saturating_sub(1).max(1);
    let hidden = rows.saturating_sub(room);
    let first = hidden * top.min(last_top) / last_top;
    let slider = Rect::new(strip.x, strip.y + (top - first.min(top)) as f32 * pitch, strip.w, visible as f32 * pitch).intersect(&strip);
    Spread { first, count: rows.min(room), slider, travel: (last_top - hidden.min(last_top)) as f32 * pitch, last_top }
}

impl Spread {
    /// The first row in view when the slider begins `y` below the top.
    fn top_at(&self, y: f32) -> usize {
        (y / self.travel.max(1.0) * self.last_top as f32).round().clamp(0.0, self.last_top as f32) as usize
    }
}

/// What a picture of the minimap was made from.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Source {
    doc: DocId,
    version: u64,
    hidden: usize,
    light: bool,
    /// Whether the background parser has coloured the text.
    parsed: bool,
}

#[derive(Debug)]
struct Drawn {
    source: Source,
    first: usize,
    count: usize,
    picture: Arc<Picture>,
}

#[derive(Debug, Default)]
pub struct Minimap {
    drawn: Option<Drawn>,
    /// The version of the text seen last, and when it was new.
    edited: Option<(u64, u64)>,
    /// When it is to be drawn again, while somebody types.
    due: Option<u64>,
}

impl Minimap {
    pub(crate) fn picture(&self) -> Option<&Arc<Picture>> {
        self.drawn.as_ref().map(|drawn| &drawn.picture)
    }
}

/// Draws the characters of a line into its pixel rows.
fn draw_line(pixels: &mut [u8], (document, line, theme): (&Document, usize, &Theme)) {
    let mut at = 0;

    for run in display_line_prefix(document, line, WIDTH as usize).runs {
        let color = theme.syntax_color(&run.scope);

        for letter in run.text.chars() {
            if at >= WIDTH as usize {
                return;
            }

            if !letter.is_whitespace() {
                for row in 0..INK_ROWS {
                    let pixel = row * ROW_BYTES + at * 4;
                    pixels[pixel..pixel + 4].copy_from_slice(&[color.r, color.g, color.b, INK]);
                }
            }

            at += 1;
        }
    }
}

/// The picture of `count` rows from `first` on; `old` is one of the same
/// text, of which the rows that both have are taken.
fn draw(document: &Document, (folds, theme): (&Folds, &Theme), (first, count): (usize, usize), old: Option<&Drawn>) -> Option<Picture> {
    let line_bytes = ROW_BYTES * PITCH;
    let mut rgba = vec![0; line_bytes * count];

    for (index, pixels) in rgba.chunks_mut(line_bytes).enumerate() {
        let row = first + index;
        let known = old.and_then(|old| Some((row.checked_sub(old.first).filter(|at| *at < old.count)?, old)));

        match known {
            Some((at, old)) => pixels.copy_from_slice(&old.picture.rgba[at * line_bytes..(at + 1) * line_bytes]),
            None => draw_line(pixels, (document, folds.line_of_row(row), theme)),
        }
    }

    Picture::new(WIDTH as u32, (count * PITCH) as u32, rgba)
}

impl Ide {
    pub(crate) fn has_minimap(&self) -> bool {
        self.settings.user.editor.minimap.unwrap_or(true)
    }

    pub fn toggle_minimap(&mut self) -> Result<(), String> {
        self.change_pref(Pref::Minimap, true)
    }

    /// The strip for the minimap at the right of an editor, when it has
    /// room for one: a split editor has none.
    pub(crate) fn minimap_strip(&self, area: Rect) -> Option<Rect> {
        let text = self.editors.active.is_some_and(|index| self.picture_doc(index).is_none());
        let shown = text && self.has_minimap() && self.editors.split.is_none() && area.w >= LEAST_EDITOR;
        shown.then(|| Rect::new(area.right() - crate::paint::SCROLLBAR_WIDTH - WIDTH, area.y, WIDTH, area.h))
    }

    /// How the active file is spread over the minimap.
    pub(crate) fn minimap_spread(&self) -> Option<Spread> {
        let strip = self.geometry.minimap?;
        let (top, visible, _) = self.scroll_extent()?;
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        Some(spread(strip, (top, visible, document.rope().line_count() - view.folds.hidden())))
    }

    fn minimap_source(&self) -> Option<Source> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let doc = self.editors.tabs.get(self.editors.active?)?.doc;
        let (version, parsed) = (document.buffer().version(), document.tree().is_some());
        Some(Source { doc, version, hidden: view.folds.hidden(), light: self.theme.is_light(), parsed })
    }

    /// Draws the minimap anew if what it shows has changed.
    pub(crate) fn update_minimap(&mut self) {
        self.editors.minimap.due = None;
        let shown = self.minimap_spread().filter(|_| !self.editors_covered());
        let Some((spread, source)) = shown.zip(self.minimap_source()) else {
            self.editors.minimap.drawn = None;
            return;
        };
        let old = self.editors.minimap.drawn.as_ref();

        if old.is_some_and(|old| (old.source, old.first, old.count) == (source, spread.first, spread.count)) {
            return;
        }

        // Every key changes the text: it is drawn when they pause.
        if old.is_some_and(|old| old.source.doc == source.doc && old.source.version != source.version) && self.minimap_waits(source.version) {
            return;
        }

        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return;
        };
        let same = self.editors.minimap.drawn.as_ref().filter(|old| old.source == source);
        let picture = draw(document, (&view.folds, &self.theme), (spread.first, spread.count), same);
        self.editors.minimap.drawn = picture.map(|picture| Drawn { source, first: spread.first, count: spread.count, picture: Arc::new(picture) });
    }

    /// Notes that the text changed; true while it changed just now.
    fn minimap_waits(&mut self, version: u64) -> bool {
        let now = self.services.clock.now_ms();
        let minimap = &mut self.editors.minimap;
        let since = match minimap.edited {
            Some((known, since)) if known == version => since,
            _ => now,
        };
        minimap.edited = Some((version, since));
        let due = since + SETTLE_MS;
        minimap.due = (now < due).then_some(due);
        minimap.due.is_some()
    }

    /// How long until the minimap is to be drawn again.
    pub(crate) fn minimap_wait(&self) -> Option<u64> {
        self.editors.minimap.due.map(|due| due.saturating_sub(self.services.clock.now_ms()))
    }

    pub(crate) fn minimap_tick(&mut self) {
        if self.minimap_wait() == Some(0) {
            self.request_redraw();
        }
    }

    /// A press on the minimap: on the slider it takes hold of it,
    /// elsewhere the text there comes to the middle of the editor.
    pub(crate) fn press_minimap(&mut self, position: Point) {
        let Some(spread) = self.minimap_spread() else {
            return;
        };
        self.focus = crate::ide::Focus::Editor;
        self.input.dragging = Some(Target::Minimap);

        if spread.slider.contains(position) {
            self.input.grab = position.y - spread.slider.y;
            return;
        }

        let strip = self.geometry.minimap.unwrap_or_default();
        let row = spread.first + ((position.y - strip.y) / PITCH as f32) as usize;
        let visible = self.editors.active_view().map_or(0, |view| view.visible_lines);
        self.scroll_to_row(row.saturating_sub(visible / 2));
        self.input.grab = self.minimap_spread().map_or(0.0, |spread| position.y - spread.slider.y);
    }

    pub(crate) fn drag_minimap(&mut self, position: Point) {
        if let Some((spread, strip)) = self.minimap_spread().zip(self.geometry.minimap) {
            self.scroll_to_row(spread.top_at(position.y - self.input.grab - strip.y));
        }
    }

    fn scroll_to_row(&mut self, row: usize) {
        if let Some((document, view)) = self.editors.active_pair_mut() {
            view.scroll_to(view.folds.line_of_row(row), document.rope());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, ManualClock};
    use aide_editor::EditorAction;
    use aide_ui::{InputEvent, Modifiers, MouseButton};
    use aide_workspace::MemoryFs;

    fn ide(lines: usize) -> (Ide, Arc<ManualClock>) {
        let clock = Arc::new(ManualClock::default());
        let mut services = test_services(MemoryFs::new().with_file("/w/a.rs", &"let a = 1;\n".repeat(lines)));
        services.clock = clock.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide.paint();
        (ide, clock)
    }

    fn picture(ide: &Ide) -> u64 {
        ide.editors.minimap.picture().unwrap().id
    }

    #[test]
    fn a_long_file_goes_through_the_strip_with_the_slider() {
        let strip = Rect::new(0.0, 0.0, 96.0, 300.0);
        let short = spread(strip, (10, 20, 50));
        assert_eq!((short.first, short.count, short.slider.y, short.slider.h), (0, 50, 30.0, 60.0));
        let (start, end) = (spread(strip, (0, 20, 1001)), spread(strip, (1000, 20, 1001)));
        assert_eq!((start.first, start.slider.y, end.first, end.slider.y), (0, 0.0, 901, 297.0));
        assert_eq!((start.top_at(0.0), start.top_at(148.5), start.top_at(900.0)), (0, 500, 1000));
        assert_eq!(spread(strip, (0, 20, 1)).top_at(5.0), 1);
    }

    #[test]
    fn it_is_drawn_again_only_when_it_shows_something_else() {
        let (mut ide, clock) = ide(3000);
        let first = picture(&ide);
        ide.edit(EditorAction::Move { motion: aide_editor::Motion::Down, extend: false });
        ide.paint();
        assert_eq!(picture(&ide), first, "the caret is not in it");
        ide.edit(EditorAction::Insert("x".into()));
        ide.paint();
        assert_eq!((picture(&ide), ide.minimap_wait()), (first, Some(SETTLE_MS)));
        clock.advance_ms(SETTLE_MS);
        ide.paint();
        assert!(picture(&ide) != first && ide.minimap_wait().is_none());
        assert_eq!(ide.scene.pictures.len(), 1);
    }

    #[test]
    fn lines_that_stay_are_copied_as_they_were_drawn() {
        let (mut ide, _) = ide(3000);
        ide.scroll_to_row(1500);
        ide.paint();
        let scrolled = ide.editors.minimap.picture().unwrap().rgba.clone();
        ide.editors.minimap.drawn = None;
        ide.paint();
        assert!(scrolled == ide.editors.minimap.picture().unwrap().rgba && scrolled.iter().any(|byte| *byte > 0));
    }

    #[test]
    fn a_click_goes_there_and_it_can_be_switched_off() {
        let (mut ide, _) = ide(3000);
        let strip = ide.geometry.minimap.unwrap();
        let position = Point::new(strip.x + 5.0, strip.y + 300.0);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        let top = ide.editors.active_view().unwrap().scroll_line;
        assert!((70..100).contains(&top), "{top}");
        ide.handle_input(InputEvent::MouseMove { position: Point::new(position.x, position.y + 100.0) });
        assert!(ide.editors.active_view().unwrap().scroll_line > top + 100);
        ide.handle_input(InputEvent::MouseUp { position, button: MouseButton::Left });
        ide.run_command("view.toggle_minimap", serde_json::Value::Null).unwrap();
        ide.paint();
        assert!(ide.geometry.minimap.is_none() && ide.editors.minimap.picture().is_none() && ide.scene.pictures.is_empty());
    }
}
