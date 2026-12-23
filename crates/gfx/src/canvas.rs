//! A picture in memory, painted without a graphics card: the splash
//! window is on screen before the graphics driver has started.

/// A colour as red, green and blue from 0 to 255, not rounded yet.
pub(crate) type Rgb = [f32; 3];

/// A box with round corners, in pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bar {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Rows of blue, green, red and an unused byte: what both the screen of
/// Windows and the surfaces of the graphics card take.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Canvas {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Canvas {
    /// A picture with the colour `paint` gives for each pixel.
    pub(crate) fn painted(width: u32, height: u32, paint: impl Fn(u32, u32) -> Rgb) -> Self {
        let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);

        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = paint(x, y).map(|channel| (channel + noise(x, y)).clamp(0.0, 255.0) as u8);
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
        }

        Self { width, height, bgra }
    }

    /// Lays `color` over a pixel; `opacity` goes from 0 to 1. Pixels
    /// outside the picture are left out.
    pub(crate) fn blend(&mut self, x: i32, y: i32, (color, opacity): (Rgb, f32)) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }

        let at = (y as usize * self.width as usize + x as usize) * 4;
        let [r, g, b] = color;

        for (channel, over) in self.bgra[at..at + 3].iter_mut().zip([b, g, r]) {
            let under = f32::from(*channel);
            *channel = (under + (over - under) * opacity.clamp(0.0, 1.0)).round() as u8;
        }
    }

    /// Fills a box whose ends are half circles.
    pub(crate) fn bar(&mut self, bar: Bar, ink: (Rgb, f32)) {
        let radius = bar.w.min(bar.h) / 2.0;
        let (left, right) = (bar.x.floor() as i32, (bar.x + bar.w).ceil() as i32);

        for y in bar.y.floor() as i32..(bar.y + bar.h).ceil() as i32 {
            for x in left..right {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let dx = (bar.x + radius - px).max(px - (bar.x + bar.w - radius)).max(0.0);
                let dy = (bar.y + radius - py).max(py - (bar.y + bar.h - radius)).max(0.0);
                let covered = (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                self.blend(x, y, (ink.0, ink.1 * covered));
            }
        }
    }

    /// Draws a picture with opacity, scaled to a square of `size` pixels.
    pub(crate) fn image(&mut self, image: &crate::icon::Pixels, (left, top): (i32, i32), size: u32) {
        for y in 0..size {
            for x in 0..size {
                let [r, g, b, a] = sample(image, (x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32);
                self.blend(left + x as i32, top + y as i32, ([r, g, b], a / 255.0));
            }
        }
    }
}

/// The colour of `image` at a place from 0 to 1, between its pixels.
fn sample(image: &crate::icon::Pixels, u: f32, v: f32) -> [f32; 4] {
    let (fx, fy) = ((u * image.width as f32 - 0.5).max(0.0), (v * image.height as f32 - 0.5).max(0.0));
    let (tx, ty) = (fx.fract(), fy.fract());
    let pixel = |x: u32, y: u32, channel: usize| {
        let (x, y) = (x.min(image.width - 1), y.min(image.height - 1));
        f32::from(image.rgba[(y * image.width + x) as usize * 4 + channel])
    };
    std::array::from_fn(|channel| {
        let row = |y: u32| pixel(fx as u32, y, channel) * (1.0 - tx) + pixel(fx as u32 + 1, y, channel) * tx;
        row(fy as u32) * (1.0 - ty) + row(fy as u32 + 1) * ty
    })
}

/// Between 0 and 1, different for each pixel: soft gradients show no
/// stripes when they are rounded unevenly.
fn noise(x: u32, y: u32) -> f32 {
    let mixed = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0xC2B2_AE3D);
    (mixed >> 16) as f32 / 65536.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Rgb = [0.0; 3];
    const RED: Rgb = [255.0, 0.0, 0.0];

    fn red_at(canvas: &Canvas, x: u32, y: u32) -> u8 {
        canvas.bgra[((y * canvas.width + x) * 4 + 2) as usize]
    }

    #[test]
    fn colours_are_laid_over_the_picture_and_never_outside_it() {
        let mut canvas = Canvas::painted(4, 2, |_, _| BLACK);
        canvas.blend(1, 1, (RED, 0.5));

        for (x, y) in [(-1, 0), (4, 0), (0, 2), (0, -1)] {
            canvas.blend(x, y, (RED, 1.0));
        }

        assert_eq!(red_at(&canvas, 1, 1), 128);
        assert_eq!(canvas.bgra.chunks(4).filter(|pixel| pixel[2] > 1).count(), 1);
    }

    #[test]
    fn a_bar_has_round_ends() {
        let mut canvas = Canvas::painted(20, 10, |_, _| BLACK);
        canvas.bar(Bar { x: 0.0, y: 0.0, w: 20.0, h: 10.0 }, (RED, 1.0));
        assert_eq!((red_at(&canvas, 10, 5), red_at(&canvas, 10, 0)), (255, 255));
        assert!(red_at(&canvas, 0, 0) < 10 && red_at(&canvas, 19, 9) < 10);
    }

    #[test]
    fn an_image_is_scaled_and_keeps_its_see_through_parts() {
        let image = crate::icon::Pixels { rgba: [[255, 0, 0, 255], [255, 0, 0, 0]].concat(), width: 2, height: 1 };
        let mut canvas = Canvas::painted(8, 8, |_, _| BLACK);
        canvas.image(&image, (0, 0), 8);
        assert!(red_at(&canvas, 0, 4) > 250);
        assert!(red_at(&canvas, 7, 4) < 5);
    }
}
