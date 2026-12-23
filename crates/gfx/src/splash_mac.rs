//! The picture of the splash window on macOS, put there by the processor.
//!
//! The graphics card cannot do it: Metal gives no frame to a window that
//! the system does not report as visible yet, and that report only comes
//! when the event loop goes on, which loading the application holds up.
//! A layer of the window with a picture in it is sent to the screen at once.

use crate::canvas::Canvas;
use crate::gpu::Gpu;
use crate::splash::{HEIGHT, WIDTH};
use crate::splash_window::Screen;
use objc2::encode::{Encode, Encoding};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::ffi::c_void;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Blue, green, red and an unused byte: 32-bit little-endian numbers
/// whose first part is skipped.
const BGRX: u32 = (2 << 12) | 6;

/// `CGRect`: the origin, then the size.
#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    origin: Pair,
    size: Extent,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pair(f64, f64);

#[repr(C)]
#[derive(Clone, Copy)]
struct Extent(f64, f64);

// SAFETY: the names and fields are those of `CGPoint`, `CGSize`, `CGRect`.
unsafe impl Encode for Pair {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

// SAFETY: as above.
unsafe impl Encode for Extent {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

// SAFETY: as above.
unsafe impl Encode for Frame {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[Pair::ENCODING, Extent::ENCODING]);
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGBitmapContextCreate(data: *mut c_void, width: usize, height: usize, bits: usize, row_bytes: usize, space: *mut c_void, info: u32) -> *mut c_void;
    fn CGBitmapContextCreateImage(context: *mut c_void) -> *mut c_void;
    fn CGContextRelease(context: *mut c_void);
    fn CGImageRelease(image: *mut c_void);
}

// For the classes `CALayer` and `CATransaction`.
#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

/// A layer over the whole splash window.
pub(crate) struct LayerScreen {
    layer: *mut AnyObject,
}

impl LayerScreen {
    /// `None` when the window has no layer to put this one in.
    pub(crate) fn open(window: &Window) -> Option<Self> {
        let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|handle| handle.as_raw()) else {
            return None;
        };
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        let frame = Frame { origin: Pair(0.0, 0.0), size: Extent(f64::from(WIDTH), f64::from(HEIGHT)) };

        // SAFETY: plain messages on the main thread to the view of an open
        // window. The layer made here is owned by this value.
        unsafe {
            let _: () = msg_send![view, setWantsLayer: true];
            let parent: *mut AnyObject = msg_send![view, layer];

            if parent.is_null() {
                return None;
            }

            let layer: *mut AnyObject = msg_send![class!(CALayer), new];
            let _: () = msg_send![layer, setFrame: frame];
            let _: () = msg_send![layer, setContentsScale: window.scale_factor()];
            let _: () = msg_send![parent, addSublayer: layer];
            Some(Self { layer })
        }
    }
}

impl Drop for LayerScreen {
    fn drop(&mut self) {
        // SAFETY: gives up what `open` made; the window keeps the layer,
        // with the last picture, for as long as it needs it.
        unsafe {
            let _: () = msg_send![self.layer, release];
        }
    }
}

/// A picture for a layer with a copy of `canvas`; null when there is no
/// memory for it. The caller releases it.
fn image_of(canvas: &Canvas) -> *mut c_void {
    let (width, height) = (canvas.width as usize, canvas.height as usize);

    // SAFETY: the sizes describe exactly the bytes of `canvas`, which are
    // only read: the picture is a copy, made before this returns.
    unsafe {
        let space = CGColorSpaceCreateDeviceRGB();
        let context = CGBitmapContextCreate(canvas.bgra.as_ptr().cast_mut().cast(), width, height, 8, width * 4, space, BGRX);
        CGColorSpaceRelease(space);

        if context.is_null() {
            return context;
        }

        let image = CGBitmapContextCreateImage(context);
        CGContextRelease(context);
        image
    }
}

impl Screen for LayerScreen {
    fn show(&mut self, canvas: &Canvas) {
        let image = image_of(canvas);

        if image.is_null() {
            return;
        }

        // SAFETY: the layer is alive and keeps the picture it is given.
        // Without actions the picture does not fade in, and flushing sends
        // it to the screen without waiting for the event loop.
        unsafe {
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            let _: () = msg_send![self.layer, setContents: image.cast::<AnyObject>()];
            let _: () = msg_send![class!(CATransaction), commit];
            let _: () = msg_send![class!(CATransaction), flush];
            CGImageRelease(image);
        }
    }

    fn into_gpu(self: Box<Self>) -> Option<Gpu> {
        None
    }
}
