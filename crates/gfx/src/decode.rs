//! Reads image files: PNG, JPEG, GIF, WebP, BMP and ICO.

use aide_ui::Picture;
use image::{ImageDecoder, ImageReader, Limits};
use std::io::Cursor;

/// More memory than this is not used for reading one file.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;
/// Larger images are kept scaled down to about this many pixels.
const MAX_PIXELS: u64 = 4_000_000;
/// What every graphics card takes.
const MAX_SIDE: u32 = 8192;

/// An image file that was read.
#[derive(Debug)]
pub struct DecodedImage {
    /// The image, made smaller when it is very large.
    pub picture: Picture,
    /// Its size in the file.
    pub width: u32,
    pub height: u32,
    pub format: String,
}

/// The size to keep an image in.
fn kept_size(width: u32, height: u32) -> (u32, u32) {
    let pixels = u64::from(width) * u64::from(height);

    if pixels <= MAX_PIXELS && width.max(height) <= MAX_SIDE {
        return (width, height);
    }

    let scale = (MAX_PIXELS as f64 / pixels as f64).sqrt().min(f64::from(MAX_SIDE) / f64::from(width.max(height)));
    let scaled = |side: u32| ((f64::from(side) * scale) as u32).max(1);
    (scaled(width), scaled(height))
}

/// Reads an image; of an animation, the first picture.
pub fn decode_image(bytes: &[u8]) -> Result<DecodedImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|error| error.to_string())?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let format = reader.format().and_then(|format| format.extensions_str().first().copied()).ok_or("not an image AIDE can show")?;
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    // Cameras store how they were held beside the picture.
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    image.apply_orientation(orientation);
    let (width, height) = (image.width(), image.height());
    let kept = kept_size(width, height);

    if kept != (width, height) {
        image = image.thumbnail_exact(kept.0, kept.1);
    }

    let picture = Picture::new(kept.0, kept.1, image.into_rgba8().into_raw()).ok_or("the image is empty")?;
    Ok(DecodedImage { picture, width, height, format: format.to_uppercase() })
}

/// The picture made no wider than `width`.
pub fn narrowed(picture: Picture, width: u32) -> Picture {
    if picture.width <= width {
        return picture;
    }

    let height = (u64::from(picture.height) * u64::from(width) / u64::from(picture.width)).max(1) as u32;
    let Picture { width: before, height: tall, rgba, .. } = picture;
    let small = image::RgbaImage::from_raw(before, tall, rgba).map(|image| image::imageops::thumbnail(&image, width, height));
    small.and_then(|image| Picture::new(width, height, image.into_raw())).expect("a picture has all of its pixels")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

    fn encoded(size: (u32, u32), format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(size.0, size.1, Rgb([200, 100, 0]))).write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn every_format_is_read() {
        for (format, name) in
            [(ImageFormat::Png, "PNG"), (ImageFormat::Jpeg, "JPG"), (ImageFormat::Gif, "GIF"), (ImageFormat::Bmp, "BMP"), (ImageFormat::WebP, "WEBP")]
        {
            let image = decode_image(&encoded((3, 2), format)).unwrap();
            assert_eq!((image.width, image.height, image.format.as_str()), (3, 2, name));
            assert!(image.picture.is_opaque() && image.picture.rgba[0].abs_diff(200) < 8, "{name}");
        }

        assert!(decode_image(b"no image").is_err() && decode_image(&encoded((3, 2), ImageFormat::Png)[..40]).is_err());
    }

    #[test]
    fn a_wide_picture_is_narrowed() {
        let picture = |width, height| Picture::new(width, height, vec![7; (width * height * 4) as usize]).unwrap();
        let small = narrowed(picture(100, 40), 50);
        assert_eq!((small.width, small.height, small.rgba[0]), (50, 20, 7));
        assert_eq!(narrowed(picture(30, 40), 50).height, 40);
    }

    #[test]
    fn a_very_large_image_is_kept_smaller() {
        assert_eq!(kept_size(2000, 2000), (2000, 2000));
        assert_eq!(kept_size(8000, 2000), (4000, 1000));
        assert_eq!(kept_size(16384, 10), (8192, 5));
        let image = decode_image(&encoded((3000, 1500), ImageFormat::Bmp)).unwrap();
        assert_eq!((image.width, image.picture.width, image.picture.height), (3000, 2828, 1414));
    }
}
