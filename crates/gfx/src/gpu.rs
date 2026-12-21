use crate::error::GfxError;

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

/// A device tuned for a small footprint: an editor draws little, so the
/// driver should not reserve large memory pools up front.
fn device_descriptor() -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..Default::default() }
}
