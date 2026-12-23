use crate::error::GfxError;
use crate::starter::OpenedGpu;
use std::sync::Arc;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

/// The wgpu device shared by the window surface and off-screen rendering.
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// Opens a device on `instance`, preferring an adapter that can present
    /// to `surface` when one is given.
    pub fn new(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Self, GfxError> {
        // The adapter the system lists first: as a rule the one that drives
        // the display. Asking for the low-power one picks an integrated
        // adapter also where the screen hangs on another; frames then cross
        // adapters, and an idle integrated adapter takes tens of
        // milliseconds to wake, which delays the first key after a pause.
        // `WGPU_POWER_PREF` (`low` or `high`) in the environment overrides it.
        let power_preference = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::None);
        let options = wgpu::RequestAdapterOptions { power_preference, compatible_surface: surface, ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&options)).map_err(|error| GfxError::NoAdapter(error.to_string()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&device_descriptor())).map_err(|error| GfxError::Device(error.to_string()))?;

        Ok(Self { instance, adapter, device, queue })
    }

    /// Opens a device without any window, for headless screenshots.
    pub fn headless() -> Result<Self, GfxError> {
        open_first(|backends| {
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = backends;
            Self::new(wgpu::Instance::new(descriptor), None)
        })
    }
}

/// The backends to open a device on, in the order to try them. Probing
/// every backend loads the drivers of each, which costs start-up time and
/// tens of megabytes; on Windows Vulkan alone starts fastest and smallest,
/// so it goes first and the rest is the fallback. `WGPU_BACKEND` in the
/// environment (`dx12`, `vulkan`, `gl`, `metal`) overrides the choice.
pub fn backend_choices() -> Vec<wgpu::Backends> {
    let preferred = if cfg!(windows) { wgpu::Backends::VULKAN } else { wgpu::Backends::all() };

    match wgpu::Backends::from_env() {
        Some(chosen) => vec![chosen],
        None if preferred == wgpu::Backends::all() => vec![preferred],
        None => vec![preferred, wgpu::Backends::all()],
    }
}

/// Runs `open` with each of the [`backend_choices`] until one works.
pub fn open_first<T>(open: impl Fn(wgpu::Backends) -> Result<T, GfxError>) -> Result<T, GfxError> {
    let mut failure = GfxError::NoAdapter("no graphics backend to try".to_string());

    for backends in backend_choices() {
        match open(backends) {
            Ok(opened) => return Ok(opened),
            Err(error) => failure = error,
        }
    }

    Err(failure)
}

/// Opens the graphics card for a window, with its surface.
pub(crate) fn open_for(event_loop: &ActiveEventLoop, window: &Arc<Window>, backends: wgpu::Backends) -> Result<OpenedGpu, GfxError> {
    let mut descriptor = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(event_loop.owned_display_handle()));
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let surface = instance.create_surface(window.clone()).map_err(|error| GfxError::Window(error.to_string()))?;
    Gpu::new(instance, Some(&surface)).map(|gpu| (gpu, surface))
}

/// The handle of a window, as Windows knows it.
#[cfg(windows)]
#[derive(Clone, Copy)]
pub(crate) struct WindowHandle {
    pub hwnd: std::num::NonZeroIsize,
    /// The program the window belongs to; Vulkan asks for it.
    instance: Option<std::num::NonZeroIsize>,
}

#[cfg(windows)]
pub(crate) fn window_handle(window: &Window) -> Option<WindowHandle> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Some(WindowHandle { hwnd: handle.hwnd, instance: handle.hinstance }),
        _ => None,
    }
}

/// Starts opening the graphics card for `window` while this thread loads
/// the application: starting the driver takes about a third of a second.
/// The caller keeps the window until the surface is gone.
#[cfg(windows)]
pub(crate) fn open_on_a_thread(event_loop: &ActiveEventLoop, window: &Window) -> Option<std::thread::JoinHandle<Result<OpenedGpu, GfxError>>> {
    let handle = window_handle(window)?;
    let display = event_loop.owned_display_handle();
    let thread = std::thread::Builder::new().name("aide-gpu".to_string());
    thread.spawn(move || open_first(|backends| open_by_handle(handle, &display, backends))).ok()
}

/// The other systems want windows used on the main thread only.
#[cfg(not(windows))]
pub(crate) fn open_on_a_thread(_event_loop: &ActiveEventLoop, _window: &Window) -> Option<std::thread::JoinHandle<Result<OpenedGpu, GfxError>>> {
    None
}

#[cfg(windows)]
fn open_by_handle(handle: WindowHandle, display: &winit::event_loop::OwnedDisplayHandle, backends: wgpu::Backends) -> Result<OpenedGpu, GfxError> {
    use winit::raw_window_handle::{RawWindowHandle, Win32WindowHandle};
    let mut descriptor = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()));
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let mut window = Win32WindowHandle::new(handle.hwnd);
    window.hinstance = handle.instance;
    let target = wgpu::SurfaceTargetUnsafe::RawHandle { raw_display_handle: None, raw_window_handle: RawWindowHandle::Win32(window) };
    // SAFETY: the window is open, and `WindowState` drops the surface
    // before it.
    let surface = unsafe { instance.create_surface_unsafe(target) }.map_err(|error| GfxError::Window(error.to_string()))?;
    Gpu::new(instance, Some(&surface)).map(|gpu| (gpu, surface))
}

/// A device tuned for a small footprint: an editor draws little, so the
/// driver should not reserve large memory pools up front.
fn device_descriptor() -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..Default::default() }
}
