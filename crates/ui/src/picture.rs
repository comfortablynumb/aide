use crate::geometry::Rect;
use crate::scene::Layer;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// An image in memory: rows of red, green, blue and opacity bytes.
#[derive(Debug)]
pub struct Picture {
    /// Tells pictures apart, so that a renderer uploads each one once.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// `None` when the bytes are not those of such an image.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let fits = width > 0 && height > 0 && rgba.len() == width as usize * height as usize * 4;
        fits.then(|| Self { id: NEXT.fetch_add(1, Ordering::Relaxed), width, height, rgba })
    }

    /// Whether nothing shines through it.
    pub fn is_opaque(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255)
    }
}

/// A picture stretched over `rect`, of which `clip` is shown.
#[derive(Debug, Clone)]
pub struct DrawPicture {
    pub layer: Layer,
    pub rect: Rect,
    pub clip: Rect,
    pub picture: Arc<Picture>,
    /// Shows the pixels of an enlarged picture as squares.
    pub crisp: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_four_bytes_for_each_pixel() {
        let (first, second) = (Picture::new(1, 1, vec![1, 2, 3, 255]).unwrap(), Picture::new(1, 1, vec![1, 2, 3, 0]).unwrap());
        assert!(first.id != second.id && first.is_opaque() && !second.is_opaque());
        assert!(Picture::new(2, 1, vec![0; 4]).is_none() && Picture::new(0, 1, Vec::new()).is_none());
    }
}
