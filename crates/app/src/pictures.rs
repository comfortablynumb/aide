//! Image files: their tab shows the picture instead of text. Only the
//! pictures in view are kept in memory; another tab reads its file again.

use crate::ide::{Focus, Ide};
use crate::tabs::DocId;
use aide_gfx::DecodedImage;
use aide_ui::{Key, KeyPress, Picture, Point, Rect};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

const EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "ico"];
/// Files above this size are not read.
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const ZOOM_STEP: f32 = 1.25;
const SMALLEST: f32 = 0.02;
const LARGEST: f32 = 64.0;
/// How far a turn of the wheel or an arrow key moves a large picture.
const PAN: f32 = 40.0;

/// Whether the file is shown as a picture, by its name.
pub fn is_picture(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

/// A picture that was read, and what is said about its file.
#[derive(Debug)]
pub struct Loaded {
    pub picture: Arc<Picture>,
    /// Its size in the file; a very large one is kept smaller.
    pub size: (u32, u32),
    pub about: String,
    pub opaque: bool,
}

#[derive(Debug, Default)]
pub enum Content {
    #[default]
    Loading,
    Ready(Loaded),
    Failed(String),
}

/// How a picture is looked at.
#[derive(Debug, Default)]
pub struct PictureView {
    pub content: Content,
    /// Screen pixels for each pixel; `None` fits it into the tab.
    pub zoom: Option<f32>,
    /// How far its middle is from the middle of the tab.
    pub pan: Point,
    /// The room it had in the last frame.
    pub area: Rect,
}

impl PictureView {
    /// The scale in effect: the chosen one, or one at which all of the
    /// picture is seen; small ones are not enlarged for that.
    pub fn scale(&self) -> f32 {
        let Content::Ready(loaded) = &self.content else {
            return 1.0;
        };
        let (width, height) = (loaded.size.0 as f32, loaded.size.1 as f32);
        self.zoom.unwrap_or_else(|| (self.area.w / width).min(self.area.h / height).clamp(SMALLEST, 1.0))
    }

    /// Where the whole picture is, which may reach outside the tab.
    pub fn place(&self) -> Rect {
        let Content::Ready(loaded) = &self.content else {
            return Rect::default();
        };
        let (scale, area) = (self.scale(), self.area);
        let (width, height) = (loaded.size.0 as f32 * scale, loaded.size.1 as f32 * scale);
        let left = area.x + (area.w - width) / 2.0 + self.pan.x;
        Rect::new(left.round(), (area.y + (area.h - height) / 2.0 + self.pan.y).round(), width, height)
    }

    fn pan_by(&mut self, x: f32, y: f32) {
        let place = self.place();
        // No further than to its edges.
        let (reach_x, reach_y) = (((place.w - self.area.w) / 2.0).max(0.0), ((place.h - self.area.h) / 2.0).max(0.0));
        self.pan = Point::new((self.pan.x + x).clamp(-reach_x, reach_x), (self.pan.y + y).clamp(-reach_y, reach_y));
    }

    fn zoom_to(&mut self, zoom: Option<f32>) {
        let before = self.scale();
        self.zoom = zoom.map(|zoom| zoom.clamp(SMALLEST, LARGEST));
        let ratio = self.scale() / before;
        self.pan = Point::new(self.pan.x * ratio, self.pan.y * ratio);
        self.pan_by(0.0, 0.0);
    }
}

type Read = (DocId, Result<Loaded, String>);

/// The pictures in view.
pub struct Pictures {
    views: BTreeMap<DocId, PictureView>,
    outbox: Sender<Read>,
    inbox: Receiver<Read>,
}

impl Default for Pictures {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { views: BTreeMap::new(), outbox, inbox }
    }
}

impl Pictures {
    pub fn of(&self, doc: DocId) -> Option<&PictureView> {
        self.views.get(&doc)
    }

    /// Lets the file be read again.
    pub(crate) fn forget(&mut self, doc: DocId) {
        self.views.remove(&doc);
    }
}

fn loaded(image: DecodedImage, bytes: usize) -> Loaded {
    let about = format!("{} \u{00D7} {} pixels \u{00B7} {} \u{00B7} {}", image.width, image.height, image.format, crate::util::file_size(bytes as u64));
    let opaque = image.picture.is_opaque();
    Loaded { picture: Arc::new(image.picture), size: (image.width, image.height), about, opaque }
}

impl Ide {
    /// The document of a tab, when it is a picture.
    pub(crate) fn picture_doc(&self, tab: usize) -> Option<DocId> {
        self.editors.document(tab).filter(|document| document.is_picture())?;
        self.editors.tabs.get(tab).map(|tab| tab.doc)
    }

    /// The picture with the keyboard focus, when one is on screen.
    pub(crate) fn picture_shown(&self) -> Option<DocId> {
        self.picture_doc(self.editors.active?).filter(|_| !self.editors_covered())
    }

    fn active_picture_mut(&mut self) -> Option<&mut PictureView> {
        let doc = self.picture_shown()?;
        self.dirty = true;
        self.editors.pictures.views.get_mut(&doc)
    }

    /// Keeps the pictures of the panes, whose rooms are `areas`, and
    /// starts reading those that are not there yet.
    pub(crate) fn sync_pictures(&mut self, panes: [Option<(usize, Rect)>; 2]) {
        let shown: Vec<(DocId, usize, Rect)> = panes.into_iter().flatten().filter_map(|(tab, area)| Some((self.picture_doc(tab)?, tab, area))).collect();
        self.editors.pictures.views.retain(|doc, _| shown.iter().any(|(known, ..)| known == doc));

        for (doc, tab, area) in shown {
            if !self.editors.pictures.views.contains_key(&doc) {
                self.read_picture(doc, tab);
            }

            if let Some(view) = self.editors.pictures.views.get_mut(&doc) {
                view.area = area;
                view.pan_by(0.0, 0.0);
            }
        }

        self.drain_pictures();
    }

    fn read_picture(&mut self, doc: DocId, tab: usize) {
        self.editors.pictures.views.insert(doc, PictureView::default());
        let Some(path) = self.editors.document(tab).and_then(|document| document.path.clone()) else {
            return;
        };
        let (fs, system, waker) = (self.services.fs.clone(), self.services.system.clone(), self.waker.clone());
        let outbox = self.editors.pictures.outbox.clone();
        self.services.background.spawn(Box::new(move || {
            let read = || {
                let size = fs.stat(&path).map_err(|error| error.to_string())?.len;

                if size > MAX_BYTES {
                    return Err(format!("the file has {}, which is too large to show", crate::util::file_size(size)));
                }

                let bytes = fs.read(&path).map_err(|error| error.to_string())?;
                system.decode_image(&bytes).map(|image| loaded(image, bytes.len()))
            };
            let _ = outbox.send((doc, read()));
            waker();
        }));
    }

    pub(crate) fn drain_pictures(&mut self) {
        while let Ok((doc, read)) = self.editors.pictures.inbox.try_recv() {
            if let Some(view) = self.editors.pictures.views.get_mut(&doc) {
                view.content = read.map_or_else(Content::Failed, Content::Ready);
                self.dirty = true;
            }
        }
    }

    /// Enlarges the picture in view, or makes it smaller; `None` fits it
    /// into the tab. False when no picture is in view.
    pub(crate) fn zoom_picture(&mut self, steps: Option<f32>) -> bool {
        if let Some(view) = self.active_picture_mut() {
            view.zoom_to(steps.map(|steps| view.scale() * ZOOM_STEP.powf(steps)));
        }

        self.picture_shown().is_some()
    }

    /// Shows each pixel of the picture as one of the screen.
    pub fn picture_actual_size(&mut self) -> Result<(), String> {
        self.active_picture_mut().map(|view| view.zoom_to(Some(1.0))).ok_or_else(|| "no picture is shown".to_string())
    }

    pub(crate) fn pan_picture(&mut self, columns: isize, rows: isize) {
        if let Some(view) = self.active_picture_mut() {
            view.pan_by(-(columns as f32) * PAN, -(rows as f32) * PAN);
        }
    }

    /// Keys of the picture in view, which has no caret.
    pub(crate) fn picture_key(&mut self, press: &KeyPress) -> bool {
        if self.focus != Focus::Editor || press.modifiers.is_command() || self.picture_shown().is_none() {
            return false;
        }

        match press.key {
            Key::Left => self.pan_picture(-1, 0),
            Key::Right => self.pan_picture(1, 0),
            Key::Up => self.pan_picture(0, -1),
            Key::Down => self.pan_picture(0, 1),
            Key::Char('+' | '=') => drop(self.zoom_picture(Some(1.0))),
            Key::Char('-') => drop(self.zoom_picture(Some(-1.0))),
            Key::Char('0') => drop(self.zoom_picture(None)),
            Key::Char('1') => drop(self.picture_actual_size()),
            Key::F(_) => return false,
            _ => {}
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.png", "100x50").with_file("/w/bad.PNG", "?").with_file("/w/b.rs", "fn b() {}\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.png").unwrap();
        ide.paint();
        ide
    }

    fn view(ide: &Ide) -> &PictureView {
        ide.editors.pictures.of(ide.picture_shown().unwrap()).unwrap()
    }

    fn press(ide: &mut Ide, key: Key) {
        ide.handle_input(InputEvent::Key(KeyPress { key, modifiers: Modifiers::NONE, text: Some("x".into()) }));
        ide.paint();
    }

    #[test]
    fn a_picture_is_shown_zoomed_and_moved() {
        let mut ide = ide();
        assert_eq!((ide.scene.pictures.len(), view(&ide).scale()), (1, 1.0), "a small one is not enlarged");
        assert!(ide.scene.nodes.iter().any(|node| node.role == "picture" && node.label.contains("100 \u{00D7} 50 pixels")));
        press(&mut ide, Key::Char('+'));
        assert_eq!(view(&ide).scale(), 1.25);
        press(&mut ide, Key::Right);
        assert_eq!(view(&ide).pan, Point::default(), "all of it is in view");
        ide.run_command("view.zoom_in", serde_json::Value::Null).unwrap();
        (0..20).for_each(|_| press(&mut ide, Key::Char('+')));
        press(&mut ide, Key::Right);
        assert_eq!(view(&ide).pan.x, -PAN);
        press(&mut ide, Key::Char('0'));
        assert_eq!((view(&ide).zoom, view(&ide).pan), (None, Point::default()));
    }

    #[test]
    fn the_file_of_a_picture_is_never_written() {
        let mut ide = ide();
        press(&mut ide, Key::Char('z'));
        ide.edit(aide_editor::EditorAction::Insert("text".into()));
        assert!(!ide.editors.document(0).unwrap().buffer().is_dirty() && ide.editors.document(0).unwrap().rope().len_chars() == 0);
        assert!(ide.save_tab(0).is_err() && ide.set_encoding(aide_workspace::Encoding::Windows1252).is_err());
        assert_eq!(ide.services.fs.read_to_string("/w/a.png").unwrap(), "100x50");
    }

    #[test]
    fn only_what_is_in_view_is_kept_and_a_changed_file_is_read_again() {
        let mut ide = ide();
        let doc = ide.picture_shown().unwrap();
        ide.services.fs.write("/w/a.png", b"200x501").unwrap();
        ide.check_disk();
        ide.paint();
        assert!(ide.changed_on_disk().is_none() && matches!(&view(&ide).content, Content::Ready(loaded) if loaded.size == (200, 501)));
        ide.open_file("/w/b.rs").unwrap();
        ide.paint();
        assert!(ide.editors.pictures.of(doc).is_none() && ide.scene.pictures.iter().all(|drawn| drawn.picture.width != 200));
        ide.open_file("/w/bad.PNG").unwrap();
        ide.zoom(Some(1.0));
        assert_eq!(ide.code_size(), 14.0, "not the code, even before the picture is there");
        ide.paint();
        assert!(matches!(&view(&ide).content, Content::Failed(_)) && ide.zoom_picture(Some(1.0)));
    }
}
