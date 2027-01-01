//! Turns a PNG file into a window icon.

use winit::window::{Icon, WindowAttributes};

/// An image as rows of red, green, blue and opacity bytes.
pub(crate) struct Pixels {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Decodes a PNG with 8 bits a channel, with or without opacity.
pub(crate) fn decode(png: &[u8]) -> Option<Pixels> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    data.truncate(info.buffer_size());

    if info.bit_depth != png::BitDepth::Eight {
        return None;
    }

    let rgba = match info.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => data.as_chunks::<3>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255]).collect(),
        _ => return None,
    };
    Some(Pixels { rgba, width: info.width, height: info.height })
}

/// The window icon for a PNG file; `None` when it cannot be used.
pub(crate) fn from_png(png: &[u8]) -> Option<Icon> {
    let pixels = decode(png)?;
    Icon::from_rgba(pixels.rgba, pixels.width, pixels.height).ok()
}

/// Windows keeps a second, larger icon for the taskbar and the window
/// switcher; the others take it from the window icon.
#[cfg(windows)]
pub(crate) fn in_taskbar(attributes: WindowAttributes, icon: Option<Icon>) -> WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    attributes.with_taskbar_icon(icon)
}

#[cfg(not(windows))]
pub(crate) fn in_taskbar(attributes: WindowAttributes, _icon: Option<Icon>) -> WindowAttributes {
    attributes
}

/// What the desktop knows a window by. On Linux that is the name of the
/// entry in the applications menu, where the icon comes from.
#[cfg(target_os = "linux")]
pub(crate) fn named(attributes: WindowAttributes, app: &str) -> WindowAttributes {
    use winit::platform::wayland::WindowAttributesExtWayland;
    let name = app.to_lowercase();
    attributes.with_name(name.clone(), name)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn named(attributes: WindowAttributes, _app: &str) -> WindowAttributes {
    attributes
}

/// Shows `png` as the icon of the application in the Dock and the
/// application switcher. A program started from a plain file, not from an
/// application bundle, has no icon there otherwise. Call it on the main
/// thread once the application has started.
#[cfg(target_os = "macos")]
pub(crate) fn show_in_dock(png: &[u8]) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: plain messages to AppKit on the main thread. `NSData` copies
    // the bytes, a picture that cannot be read comes back as nil and is
    // left alone, and the application keeps the image it is given.
    unsafe {
        let data: *mut AnyObject = msg_send![class!(NSData), dataWithBytes: png.as_ptr().cast::<std::ffi::c_void>(), length: png.len()];
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithData: data];

        if image.is_null() {
            return;
        }

        let application: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![application, setApplicationIconImage: image];
    }
}

/// Elsewhere the icon of the window is the icon of the application.
#[cfg(not(target_os = "macos"))]
pub(crate) fn show_in_dock(_png: &[u8]) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(data).unwrap();
        bytes
    }

    #[test]
    fn decodes_pictures_with_and_without_opacity() {
        let with = decode(&encoded(png::ColorType::Rgba, &[1, 2, 3, 4, 5, 6, 7, 8])).unwrap();
        assert_eq!((with.rgba, with.width, with.height), (vec![1, 2, 3, 4, 5, 6, 7, 8], 2, 1));
        let without = decode(&encoded(png::ColorType::Rgb, &[1, 2, 3, 5, 6, 7])).unwrap();
        assert_eq!(without.rgba, [1, 2, 3, 255, 5, 6, 7, 255]);
        assert!(decode(&encoded(png::ColorType::Grayscale, &[1, 2])).is_none());
        assert!(decode(b"not a picture").is_none());
    }

    #[test]
    fn the_icon_of_the_application_can_be_used() {
        let pixels = decode(include_bytes!("../../../assets/aide-64.png")).unwrap();
        assert_eq!((pixels.width, pixels.height, pixels.rgba.len()), (64, 64, 64 * 64 * 4));
    }
}
