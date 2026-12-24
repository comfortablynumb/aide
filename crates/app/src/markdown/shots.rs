//! The images in the rendered view of a Markdown file. Only those near
//! the part on screen are kept in memory.

use crate::ide::Ide;
use aide_ui::Picture;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Wider images are kept smaller: the text is no wider than this on a
/// screen of a high density.
const KEPT_WIDTH: u32 = 1280;
/// Files above this size are not read.
const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Default)]
struct Shot {
    /// Its size in the file, once it was read.
    size: Option<(u32, u32)>,
    picture: Option<Arc<Picture>>,
    reading: bool,
    failed: bool,
}

struct Read {
    path: String,
    image: Result<((u32, u32), Picture), String>,
}

/// Images by the path of their file.
pub(crate) struct Shots {
    shots: BTreeMap<String, Shot>,
    /// Changes when a size becomes known, which moves what follows.
    pub(super) sizes: u64,
    outbox: Sender<Read>,
    inbox: Receiver<Read>,
}

impl Default for Shots {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { shots: BTreeMap::new(), sizes: 0, outbox, inbox }
    }
}

impl std::fmt::Debug for Shots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.shots.iter()).finish()
    }
}

impl Shots {
    pub(super) fn size(&self, path: &str) -> Option<(u32, u32)> {
        self.shots.get(path)?.size
    }

    pub(crate) fn picture(&self, path: &str) -> Option<&Arc<Picture>> {
        self.shots.get(path)?.picture.as_ref()
    }

    pub(super) fn clear(&mut self) {
        self.shots.clear();
    }

    fn take(&mut self, read: Read) {
        // What was forgotten in the meantime is not wanted any more.
        let Some(shot) = self.shots.get_mut(&read.path) else {
            return;
        };
        shot.reading = false;

        match read.image {
            Ok((size, picture)) => {
                self.sizes += u64::from(shot.size != Some(size));
                (shot.size, shot.picture) = (Some(size), Some(Arc::new(picture)));
            }
            Err(_) => shot.failed = true,
        }
    }
}

impl Ide {
    /// Reads the images that stand between `near` and lets go of others.
    pub(super) fn sync_shots(&mut self, near: Range<f32>) {
        let Some(laid) = &self.editors.previews.laid else {
            return;
        };
        let wanted: Vec<String> = laid.pictures.iter().filter(|(_, at)| at.end >= near.start && at.start <= near.end).map(|(path, _)| path.clone()).collect();
        let shots = &mut self.editors.previews.shots.shots;
        shots.iter_mut().filter(|(path, _)| !wanted.contains(path)).for_each(|(_, shot)| shot.picture = None);

        for path in wanted {
            let shot = self.editors.previews.shots.shots.entry(path.clone()).or_default();

            if shot.picture.is_none() && !shot.reading && !shot.failed {
                shot.reading = true;
                self.read_shot(path);
            }
        }
    }

    fn read_shot(&self, path: String) {
        let (fs, system, waker) = (self.services.fs.clone(), self.services.system.clone(), self.waker.clone());
        let outbox = self.editors.previews.shots.outbox.clone();
        self.services.background.spawn(Box::new(move || {
            let read = || {
                let size = fs.stat(&path).map_err(|error| error.to_string())?.len;

                if size > MAX_BYTES {
                    return Err("too large".to_string());
                }

                let bytes = fs.read(&path).map_err(|error| error.to_string())?;
                system.decode_image(&bytes).map(|image| ((image.width, image.height), aide_gfx::narrowed(image.picture, KEPT_WIDTH)))
            };
            let image = read();
            let _ = outbox.send(Read { path, image });
            waker();
        }));
    }

    /// Takes the images that were read.
    pub(crate) fn drain_shots(&mut self) {
        while let Ok(read) = self.editors.previews.shots.inbox.try_recv() {
            self.editors.previews.shots.take(read);
            self.dirty = true;
        }
    }
}
