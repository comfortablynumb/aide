//! What a rename would change, listed in the Usages tool window before
//! it is made. Files can be left out.

use super::rewrite::{Failed, Order};
use crate::ide::{Focus, Ide};
use crate::panels::{PanelLine, Tone};
use crate::run::Location;
use crate::util::count_of;
use aide_lsp::FileEdits;
use aide_text::{Edit, Rope, RopeExt};
use aide_ui::{Key, KeyPress};
use aide_workspace::relative_to;
use serde::Serialize;

const WINDOW: &str = "usages";
/// Characters shown before the first change of a line.
const LEAD: usize = 100;
/// And after the last.
const TAIL: usize = 300;

/// A part of a line: kept, or replaced by another text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    Same(String),
    Replaced { old: String, new: String },
}

/// A line that is changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// Of the first change in it, 1-based.
    pub line: usize,
    pub column: usize,
    pub pieces: Vec<Piece>,
}

/// A line before and after, for tools.
#[derive(Debug, Serialize)]
pub(crate) struct PlaceShown {
    line: usize,
    before: String,
    after: String,
}

impl Place {
    /// The line with the old texts, or with the new ones.
    fn text(&self, new: bool) -> String {
        let part = |piece: &Piece| match piece {
            Piece::Same(text) => text.clone(),
            Piece::Replaced { old, new: text } => if new { text } else { old }.clone(),
        };
        self.pieces.iter().map(part).collect()
    }

    /// Both in one line, as the list shows it.
    fn both(&self) -> String {
        let part = |piece: &Piece| match piece {
            Piece::Same(text) => text.clone(),
            Piece::Replaced { old, new } => format!("{old}\u{2192}{new}"),
        };
        self.pieces.iter().map(part).collect()
    }

    pub(crate) fn shown(&self) -> PlaceShown {
        PlaceShown { line: self.line, before: self.text(false), after: self.text(true) }
    }
}

/// The start of a line up to its first change, without its indentation;
/// of a very long one only the end.
fn lead(text: &str) -> String {
    let text = text.trim_start();
    let count = text.chars().count();

    match count > LEAD {
        true => format!("\u{2026}{}", text.chars().skip(count - LEAD).collect::<String>()),
        false => text.to_string(),
    }
}

/// The lines of `text` that `edits` change; they are sorted.
pub(crate) fn places_of(text: &Rope, edits: &[Edit]) -> Vec<Place> {
    let line_of = |edit: &Edit| text.char_to_line(edit.start);
    edits.chunk_by(|first, second| line_of(first) == line_of(second)).map(|edits| place_of(text, edits)).collect()
}

/// A line with the changes in it.
fn place_of(text: &Rope, edits: &[Edit]) -> Place {
    let point = text.offset_to_point(edits[0].start);
    let (mut at, end) = (text.line_start(point.line), text.line_end(point.line));
    let mut pieces = Vec::new();

    for edit in edits {
        let same = text.slice(at.min(edit.start)..edit.start).to_string();
        pieces.push(Piece::Same(if pieces.is_empty() { lead(&same) } else { same }));
        let (old, new) = (text.slice(edit.start..edit.end.min(end).max(edit.start)).to_string(), edit.text.lines().next().unwrap_or_default().to_string());
        pieces.push(Piece::Replaced { old, new });
        at = edit.end;
    }

    pieces.push(Piece::Same(text.slice(at.min(end)..end.min(at + TAIL).max(at.min(end))).to_string()));
    pieces.retain(|piece| *piece != Piece::Same(String::new()));
    Place { line: point.line + 1, column: point.column + 1, pieces }
}

/// A file in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Previewed {
    pub file: FileEdits,
    /// Fingerprint of the text that was looked at.
    pub expects: u64,
    pub included: bool,
    pub places: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preview {
    pub title: String,
    pub files: Vec<Previewed>,
}

/// A row of the list: a file, or a line of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PreviewRow {
    pub file: usize,
    pub place: Option<usize>,
}

impl Preview {
    pub(crate) fn rows(&self) -> impl Iterator<Item = PreviewRow> + '_ {
        self.files.iter().enumerate().flat_map(|(file, previewed)| {
            let places = (0..previewed.places.len()).map(Some);
            std::iter::once(None).chain(places).map(move |place| PreviewRow { file, place })
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.files.iter().map(|file| 1 + file.places.len()).sum()
    }

    /// Files that are changed when it is made.
    pub(crate) fn included(&self) -> usize {
        self.files.iter().filter(|file| file.included).count()
    }

    fn line(&self, row: PreviewRow, root: &str) -> PanelLine {
        let previewed = &self.files[row.file];
        let path = &previewed.file.path;
        let (text, place) = match row.place.map(|place| &previewed.places[place]) {
            Some(place) => (format!("{:>6}  {}", place.line, place.both()), Some(place)),
            None => (format!("{}  ({})", relative_to(path, root), count_of(previewed.places.len(), "line", "s")), previewed.places.first()),
        };
        let location = place.map(|place| Location { path: path.clone(), line: place.line, column: place.column });
        PanelLine { text, tone: if previewed.included { Tone::Normal } else { Tone::Dim }, location }
    }

    /// The rows from `first` on as text.
    pub(crate) fn lines(&self, root: &str, (first, count): (usize, usize)) -> Vec<PanelLine> {
        self.rows().skip(first).take(count).map(|row| self.line(row, root)).collect()
    }
}

impl Ide {
    /// Lists what the worker found out about the files.
    pub(super) fn show_preview(&mut self, title: String, found: Vec<Result<Previewed, Failed>>) {
        let files: Result<Vec<Previewed>, Failed> = found.into_iter().collect();

        match files {
            Ok(files) => {
                let count = files.iter().map(|file| file.places.len()).sum();
                self.set_status(format!("{title}: {} in {}", count_of(count, "line", "s"), count_of(files.len(), "file", "s")));
                self.list_usages(Vec::new());
                self.lsp.refactor.preview = Some(Preview { title, files });
            }
            Err(failed) => self.set_status(format!("{title}: {} cannot be read: {}", failed.path, failed.why)),
        }
    }

    /// Takes a file of the preview out, or in again.
    pub(crate) fn toggle_previewed(&mut self, file: usize) {
        if let Some(file) = self.lsp.refactor.preview.as_mut().and_then(|preview| preview.files.get_mut(file)) {
            file.included = !file.included;
        }

        self.focus = Focus::Panel(WINDOW.to_string());
        self.request_redraw();
    }

    /// Makes the previewed change in the files that are still in it.
    pub fn apply_preview(&mut self) -> Result<(), String> {
        let preview = self.lsp.refactor.preview.as_ref().ok_or("nothing is being previewed")?;
        let chosen = preview.files.iter().filter(|file| file.included);
        let orders: Vec<Order> = chosen.map(|file| Order { file: file.file.clone(), expects: Some(file.expects) }).collect();

        if orders.is_empty() {
            return Err("every file is left out".to_string());
        }

        let title = preview.title.clone();
        self.change_files(&title, orders)?;
        self.close_preview();
        Ok(())
    }

    /// Gives up the previewed change.
    pub fn close_preview(&mut self) {
        if self.lsp.refactor.preview.take().is_some() {
            self.dock.hide(WINDOW);
            self.focus = Focus::Editor;
            self.request_redraw();
        }
    }

    /// Keys of the list: Space takes the file of the row out or in,
    /// Ctrl+Enter makes the change.
    pub(crate) fn preview_key(&mut self, press: &KeyPress) -> bool {
        let Some(preview) = self.lsp.refactor.preview.as_ref().filter(|_| self.focus == Focus::Panel(WINDOW.to_string())) else {
            return false;
        };
        let selected = self.panels.get(WINDOW).and_then(|state| state.selected).unwrap_or(0);
        let file = preview.rows().nth(selected).map(|row| row.file);

        match (press.key, press.modifiers.is_command()) {
            (Key::Space, false) => file.into_iter().for_each(|file| self.toggle_previewed(file)),
            (Key::Enter, true) => {
                let done = self.apply_preview();
                self.status_of(done);
            }
            _ => return false,
        }

        true
    }
}
