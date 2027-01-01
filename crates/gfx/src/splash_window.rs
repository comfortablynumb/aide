//! The splash window: small, without a frame, on screen while the
//! application loads.

use crate::canvas::Canvas;
use crate::error::GfxError;
use crate::fonts::SharedFonts;
use crate::gpu::{open_first, Gpu};
use crate::splash::{SplashPicture, SplashText, HEIGHT, WIDTH};
use crate::window::surface_configuration;
use std::sync::Arc;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowId};

/// Puts a finished picture on the splash window.
pub(crate) trait Screen {
    fn show(&mut self, canvas: &Canvas);
    /// The graphics card, where one was opened to show the picture.
    fn into_gpu(self: Box<Self>) -> Option<Gpu>;
}

pub(crate) struct SplashWindow {
    picture: SplashPicture,
    fonts: SharedFonts,
    note: String,
    /// Before the window: a surface goes before what it draws on.
    screen: Box<dyn Screen>,
    window: Arc<Window>,
}

impl SplashWindow {
    pub(crate) fn open(event_loop: &ActiveEventLoop, (text, icon_png): (&SplashText, Option<&[u8]>), fonts: SharedFonts) -> Result<Self, GfxError> {
        let icon = icon_png.and_then(crate::icon::decode);
        let window = Arc::new(event_loop.create_window(attributes(event_loop, text)).map_err(|error| GfxError::Window(error.to_string()))?);
        let picture = SplashPicture::new(text, icon, (&mut *fonts.borrow_mut(), window.scale_factor() as f32));
        let screen = screen_of(event_loop, &window)?;
        let mut splash = Self { picture, fonts, note: "Starting\u{2026}".to_string(), screen, window };
        splash.window.set_visible(true);
        splash.paint();
        splash.window.request_redraw();
        Ok(splash)
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Says what is being loaded.
    pub(crate) fn say(&mut self, note: &str) {
        self.note = note.to_string();
        self.paint();
    }

    pub(crate) fn paint(&mut self) {
        let canvas = self.picture.with_note(&self.note, &mut *self.fonts.borrow_mut());
        self.screen.show(&canvas);
    }

    /// Hands over the graphics card, if it used it. The window stays with
    /// the last picture until it is dropped.
    pub(crate) fn finish(self) -> (Arc<Window>, Option<Gpu>) {
        (self.window, self.screen.into_gpu())
    }
}

fn attributes(event_loop: &ActiveEventLoop, text: &SplashText) -> WindowAttributes {
    let size = LogicalSize::new(f64::from(WIDTH), f64::from(HEIGHT));
    let attributes = Window::default_attributes().with_title(text.name).with_inner_size(size).with_decorations(false).with_resizable(false);
    let attributes = crate::icon::named(without_button(attributes.with_visible(false)), text.name);

    match event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next()) {
        Some(monitor) => {
            let (origin, room) = (monitor.position(), monitor.size());
            let own = size.to_physical::<i32>(monitor.scale_factor());
            attributes.with_position(PhysicalPosition::new(origin.x + (room.width as i32 - own.width) / 2, origin.y + (room.height as i32 - own.height) / 2))
        }
        None => attributes,
    }
}

/// No button in the taskbar: the main window gets that.
#[cfg(windows)]
fn without_button(attributes: WindowAttributes) -> WindowAttributes {
    use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
    attributes.with_skip_taskbar(true).with_undecorated_shadow(true).with_corner_preference(CornerPreference::Round)
}

#[cfg(not(windows))]
fn without_button(attributes: WindowAttributes) -> WindowAttributes {
    attributes
}

/// Windows takes the picture as it is, long before the driver of the
/// graphics card has started.
#[cfg(windows)]
fn screen_of(event_loop: &ActiveEventLoop, window: &Arc<Window>) -> Result<Box<dyn Screen>, GfxError> {
    match crate::gpu::window_handle(window) {
        Some(handle) => Ok(Box::new(gdi::GdiScreen(handle.hwnd.get()))),
        None => Ok(Box::new(GpuScreen::open(event_loop, window)?)),
    }
}

/// macOS shows a layer with the picture while the application loads.
#[cfg(target_os = "macos")]
fn screen_of(event_loop: &ActiveEventLoop, window: &Arc<Window>) -> Result<Box<dyn Screen>, GfxError> {
    match crate::splash_mac::LayerScreen::open(window) {
        Some(screen) => Ok(Box::new(screen)),
        None => Ok(Box::new(GpuScreen::open(event_loop, window)?)),
    }
}

/// Elsewhere the graphics card shows it; the main window uses it after.
#[cfg(not(any(windows, target_os = "macos")))]
fn screen_of(event_loop: &ActiveEventLoop, window: &Arc<Window>) -> Result<Box<dyn Screen>, GfxError> {
    Ok(Box::new(GpuScreen::open(event_loop, window)?))
}

struct GpuScreen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    window: Arc<Window>,
}

impl GpuScreen {
    fn open(event_loop: &ActiveEventLoop, window: &Arc<Window>) -> Result<Self, GfxError> {
        let (gpu, surface) = open_first(|backends| crate::gpu::open_for(event_loop, window, backends))?;
        let size = window.inner_size();
        let mut config = surface_configuration(&surface, &gpu, (size.width.max(1), size.height.max(1)))?;
        config.usage |= surface.get_capabilities(&gpu.adapter).usages & wgpu::TextureUsages::COPY_DST;
        surface.configure(&gpu.device, &config);
        Ok(Self { surface, config, gpu, window: window.clone() })
    }
}

impl Screen for GpuScreen {
    fn show(&mut self, canvas: &Canvas) {
        let fits = (canvas.width, canvas.height) == (self.config.width, self.config.height);

        if !fits || !self.config.usage.contains(wgpu::TextureUsages::COPY_DST) {
            return;
        }

        let Some(frame) = crate::window::acquire(&self.surface, &self.config, (&self.gpu.device, &self.window)) else {
            return;
        };
        let rows = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(canvas.width * 4), rows_per_image: None };
        let size = wgpu::Extent3d { width: canvas.width, height: canvas.height, depth_or_array_layers: 1 };
        self.gpu.queue.write_texture(frame.texture.as_image_copy(), &canvas.bgra, rows, size);
        self.gpu.queue.submit([]);
        self.gpu.queue.present(frame);
    }

    fn into_gpu(self: Box<Self>) -> Option<Gpu> {
        Some(self.gpu)
    }
}

#[cfg(windows)]
mod gdi {
    use super::{Canvas, Gpu, Screen};
    use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC, SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};

    /// A window drawn on by the processor, by its handle.
    pub(super) struct GdiScreen(pub isize);

    impl Screen for GdiScreen {
        fn show(&mut self, canvas: &Canvas) {
            let (width, height) = (canvas.width, canvas.height);
            let window = self.0 as *mut std::ffi::c_void;
            // SAFETY: the window is open while this value exists, the
            // header describes exactly the bytes of `canvas`, and the
            // drawing context is given back.
            unsafe {
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    // Negative: the first row is the top one.
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..std::mem::zeroed()
                };
                let context = GetDC(window);
                SetDIBitsToDevice(context, 0, 0, width, height, 0, 0, 0, height, canvas.bgra.as_ptr().cast(), &info, DIB_RGB_COLORS);
                ReleaseDC(window, context);
            }
        }

        fn into_gpu(self: Box<Self>) -> Option<Gpu> {
            None
        }
    }
}
