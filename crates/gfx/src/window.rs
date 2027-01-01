use crate::dialog::{DialogSpec, DialogWindow};
use crate::error::GfxError;
use crate::fonts::{FontMeasurer, SharedFonts};
use crate::gpu::Gpu;
use crate::keys;
use crate::pacer::FramePacer;
use crate::readback::encode_png;
use crate::renderer::{FrameContent, FrameInfo, SceneRenderer, TARGET_FORMAT};
use crate::starter::OpenedGpu;
use aide_ui::{Color, DrawPicture, DrawRect, DrawText, InputEvent, Key, KeyPress, Modifiers, MouseButton, Point, Rect, TextMeasurer};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};
use winit::window::{Theme, Window, WindowId};

const MULTI_CLICK: Duration = Duration::from_millis(400);

/// Wakes the UI thread from any other thread.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct WindowConfig {
    pub title: String,
    pub width: f64,
    pub height: f64,
    /// The window's icon as a PNG file, shown in the title bar and the
    /// taskbar where the system has them.
    pub icon_png: Option<&'static [u8]>,
    /// A large picture of the application as a PNG file, for the Dock of
    /// macOS; the other systems use `icon_png`.
    pub dock_png: Option<&'static [u8]>,
    /// What the splash window says while the application loads.
    pub splash: crate::splash::SplashText,
}

impl WindowConfig {
    /// The largest picture of the application there is.
    pub(crate) fn dock_or_icon(&self) -> Option<&'static [u8]> {
        self.dock_png.or(self.icon_png)
    }
}

/// The display list of one frame.
pub struct Frame<'a> {
    pub rects: &'a [DrawRect],
    pub texts: &'a [DrawText],
    pub pictures: &'a [DrawPicture],
    pub clear: Color,
}

/// The shape of the mouse pointer over the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Arrow,
    /// Over an edge that is dragged up and down.
    ResizeRows,
    /// Over an edge that is dragged left and right.
    ResizeColumns,
    /// Over text that can be selected.
    Text,
    /// Over a link.
    Hand,
}

/// What the window loop needs from the application.
/// How long a frame took, in microseconds: building its content in the
/// app, then drawing and presenting it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameTimes {
    pub build_us: u64,
    pub render_us: u64,
    /// Parts of `render_us`: waiting for the surface, the stages of
    /// drawing, and handing the frame to the system.
    pub acquire_us: u64,
    pub stages: crate::renderer::RenderStages,
    pub present_us: u64,
}

pub trait WindowApp {
    /// The shape the mouse pointer has over what was painted last.
    fn pointer(&self) -> Pointer {
        Pointer::Arrow
    }

    /// Where the caret was painted last, in the main window or in the
    /// dialog: the system shows what is being composed beside it.
    fn caret(&self, _dialog: bool) -> Option<Rect> {
        None
    }

    /// Called once, when the window exists and background work may start.
    /// The measurer shares the renderer's fonts and stays valid for the run.
    fn start(&mut self, waker: Waker, measurer: Rc<dyn TextMeasurer>);
    fn input(&mut self, event: InputEvent);
    /// Called after a [`Waker`] fired or a timer elapsed.
    fn wake(&mut self);
    /// Returns true once per change that requires painting.
    fn take_redraw(&mut self) -> bool;
    fn frame(&mut self, size: Point) -> Frame<'_>;
    /// Called when a frame of the main window reached the screen.
    fn frame_presented(&mut self, _times: FrameTimes) {}
    fn title(&self) -> String;
    /// Whether the title bar is light or dark; `None` leaves it to the
    /// system, whose choice [`WindowApp::system_theme`] is told.
    fn title_bar_light(&self) -> Option<bool> {
        None
    }
    /// Whether the system is set to light colours, at the start and when
    /// the user changes it.
    fn system_theme(&mut self, _light: bool) {}
    /// Whether the app has something to tell its user, who is in another
    /// program: the window is marked on the taskbar or in the Dock.
    fn calls_user(&self) -> bool {
        false
    }
    /// The window's close button was pressed; [`WindowApp::should_exit`]
    /// says when the window may go.
    fn close_requested(&mut self);
    fn should_exit(&self) -> bool;
    /// Delay until the app wants a `wake` call (caret blink, debounce).
    fn next_timer(&self) -> Option<Duration>;
    /// Returns true when the next frame should also be captured.
    fn take_screenshot_request(&mut self) -> bool;
    fn screenshot_ready(&mut self, png: Result<Vec<u8>, String>);
    /// The dialog or popup to show in a window of its own, if any.
    fn dialog(&self) -> Option<DialogSpec>;
    fn dialog_frame(&mut self, size: Point) -> Frame<'_>;
    /// Mouse input of the dialog window, in its own coordinates.
    fn dialog_input(&mut self, event: InputEvent);
    /// The dialog window's close button was pressed.
    fn dialog_closed(&mut self);
}

impl WindowState {
    /// Gives the title bar the brightness the app asks for. When that is
    /// left to the system from now on, returns what the system has.
    fn show_theme(&mut self, light: Option<bool>) -> Option<bool> {
        if self.light == Some(light) {
            return None;
        }

        self.light = Some(light);
        self.window.set_theme(light.map(|light| if light { Theme::Light } else { Theme::Dark }));
        self.window.theme().filter(|_| light.is_none()).map(|theme| theme == Theme::Light)
    }

    /// Marks the window while the app calls its user.
    fn call_user(&mut self, calls: bool) {
        if calls != self.calls_user {
            self.calls_user = calls;
            self.window.request_user_attention(calls.then_some(winit::window::UserAttentionType::Informational));
        }
    }

    /// Gives the mouse pointer the shape the app asks for.
    fn show_pointer(&mut self, pointer: Pointer) {
        use winit::window::CursorIcon;

        if pointer != self.pointer {
            self.pointer = pointer;
            self.window.set_cursor(match pointer {
                Pointer::Arrow => CursorIcon::Default,
                Pointer::ResizeRows => CursorIcon::NsResize,
                Pointer::ResizeColumns => CursorIcon::EwResize,
                Pointer::Text => CursorIcon::Text,
                Pointer::Hand => CursorIcon::Pointer,
            });
        }
    }
}

/// The windows come before the application, so that they are closed first:
/// it may take a while to end what it runs.
pub(crate) struct Runner<A: WindowApp> {
    waker: Waker,
    /// Set while a wake-up waits in the event queue.
    wake_queued: Arc<AtomicBool>,
    pub(crate) dialog: Option<DialogWindow>,
    pub(crate) state: Option<WindowState>,
    pub(crate) app: A,
    pub(crate) focus: crate::dialog::AppFocus,
    pub(crate) error: Option<GfxError>,
}

pub(crate) struct WindowState {
    pub(crate) gpu: Gpu,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    pub(crate) renderer: SceneRenderer,
    fonts: SharedFonts,
    pub(crate) modifiers: ModifiersState,
    cursor: Point,
    /// The shape the mouse pointer was given last.
    pointer: Pointer,
    /// The app calls its user.
    calls_user: bool,
    clicks: ClickTracker,
    shift_alone: bool,
    title: String,
    /// What the title bar was given last.
    light: Option<Option<bool>>,
    /// When frames are painted.
    pacer: FramePacer,
    pub(crate) window: Arc<Window>,
}

#[derive(Default)]
pub(crate) struct ClickTracker {
    last: Option<(Instant, Point)>,
    count: u8,
}

impl ClickTracker {
    pub(crate) fn register(&mut self, position: Point) -> u8 {
        let now = Instant::now();
        let repeated = self
            .last
            .is_some_and(|(time, point)| now.duration_since(time) < MULTI_CLICK && (point.x - position.x).abs() < 4.0 && (point.y - position.y).abs() < 4.0);
        self.count = if repeated { self.count % 3 + 1 } else { 1 };
        self.last = Some((now, position));
        self.count
    }
}

impl WindowState {
    /// The window with the graphics card `open` gives for it.
    pub(crate) fn new(
        config: &WindowConfig,
        (window, fonts): (Arc<Window>, SharedFonts),
        open: impl FnOnce(&Arc<Window>) -> Result<OpenedGpu, GfxError>,
    ) -> Result<Self, GfxError> {
        let (gpu, surface) = open(&window)?;
        let size = window.inner_size();
        let surface_config = surface_configuration(&surface, &gpu, (size.width.max(1), size.height.max(1)))?;
        surface.configure(&gpu.device, &surface_config);
        let renderer = SceneRenderer::new(&gpu, fonts.clone());

        Ok(Self {
            gpu,
            surface,
            surface_config,
            renderer,
            fonts,
            modifiers: ModifiersState::empty(),
            cursor: Point::default(),
            pointer: Pointer::Arrow,
            calls_user: false,
            clicks: ClickTracker::default(),
            shift_alone: false,
            title: config.title.clone(),
            light: None,
            pacer: FramePacer::new(Instant::now()),
            window,
        })
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn logical_size(&self) -> Point {
        Point::new(self.surface_config.width as f32 / self.scale(), self.surface_config.height as f32 / self.scale())
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.surface_config.width = width.max(1);
        self.surface_config.height = height.max(1);
        self.surface.configure(&self.gpu.device, &self.surface_config);
    }
}

pub(crate) fn surface_configuration(surface: &wgpu::Surface<'_>, gpu: &Gpu, size: (u32, u32)) -> Result<wgpu::SurfaceConfiguration, GfxError> {
    let capabilities = surface.get_capabilities(&gpu.adapter);
    let formats = capabilities.formats;
    let (format, view_formats) = if formats.contains(&TARGET_FORMAT) {
        (TARGET_FORMAT, vec![])
    } else if formats.contains(&wgpu::TextureFormat::Bgra8Unorm) {
        (wgpu::TextureFormat::Bgra8Unorm, vec![TARGET_FORMAT])
    } else {
        return Err(GfxError::Window(format!("surface does not support BGRA8 (has {formats:?})")));
    };

    Ok(wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: size.0,
        height: size.1,
        present_mode: crate::pacer::present_mode(&capabilities.present_modes),
        alpha_mode: wgpu::CompositeAlphaMode::Opaque,
        view_formats,
        desired_maximum_frame_latency: 1,
        color_space: wgpu::SurfaceColorSpace::Auto,
    })
}

/// The main window, not shown yet: it appears with its first frame.
pub(crate) fn hidden_window(event_loop: &ActiveEventLoop, config: &WindowConfig) -> Result<Arc<Window>, GfxError> {
    let icon = config.icon_png.and_then(crate::icon::from_png);
    let attributes = Window::default_attributes().with_inner_size(LogicalSize::new(config.width, config.height)).with_title(&config.title);
    let attributes = crate::icon::in_taskbar(attributes.with_window_icon(icon.clone()), icon).with_visible(false);
    let attributes = crate::icon::named(attributes, config.splash.name);
    let window = Arc::new(event_loop.create_window(attributes).map_err(|error| GfxError::Window(error.to_string()))?);

    // Accents typed with a dead key arrive this way on a Mac.
    window.set_ime_allowed(true);
    crate::keys::repeat_held_keys();

    if let Some(png) = config.dock_png {
        crate::icon::show_in_dock(png);
    }

    Ok(window)
}

impl<A: WindowApp> Runner<A> {
    pub(crate) fn new(app: A, state: WindowState, (waker, wake_queued): (Waker, Arc<AtomicBool>)) -> Self {
        Self { app, waker, wake_queued, state: Some(state), dialog: None, focus: Default::default(), error: None }
    }

    /// Starts the application in its window and shows it.
    pub(crate) fn begin(&mut self, event_loop: &ActiveEventLoop) {
        let Some(state) = &self.state else {
            return;
        };
        let (size, window) = (state.logical_size(), state.window.clone());
        let measurer: Rc<dyn TextMeasurer> = Rc::new(FontMeasurer(state.fonts.clone()));
        self.app.start(self.waker.clone(), measurer);
        self.send(InputEvent::Resize { width: size.x, height: size.y });
        self.after_event(event_loop);
        window.set_visible(true);
        window.focus_window();
        // What was painted while the window was hidden may be lost.
        window.request_redraw();
    }

    pub(crate) fn fail(&mut self, event_loop: &ActiveEventLoop, error: GfxError) {
        self.error = Some(error);
        event_loop.exit();
    }

    fn send(&mut self, event: InputEvent) {
        if self.state.is_some() {
            self.app.input(event);
        }
    }

    /// Takes the windows off the screen at once; closing them takes the
    /// graphics driver a moment.
    fn hide_windows(&self) {
        if let Some(dialog) = &self.dialog {
            dialog.window.set_visible(false);
        }

        if let Some(state) = &self.state {
            state.window.set_visible(false);
        }
    }

    /// Runs after every event: exit, retitle and schedule painting.
    fn after_event(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.should_exit() {
            self.hide_windows();
            event_loop.exit();
            return;
        }

        self.sync_dialog(event_loop);
        let Some(state) = &mut self.state else {
            return;
        };

        let title = self.app.title();

        if title != state.title {
            state.window.set_title(&title);
            state.title = title;
        }

        if let Some(light) = state.show_theme(self.app.title_bar_light()) {
            self.app.system_theme(light);
        }

        state.show_pointer(self.app.pointer());
        state.call_user(self.app.calls_user());

        // A change is painted right away, or (when a frame was shown a
        // moment ago) at the time `about_to_wait` wakes the loop for.
        if !state.pacer.paint_now(self.app.take_redraw(), Instant::now()) {
            return;
        }

        if let Err(error) = self.redraw() {
            self.fail(event_loop, error);
        }
    }

    fn redraw(&mut self) -> Result<(), GfxError> {
        let Some(state) = &mut self.state else {
            return Ok(());
        };
        let info = FrameInfo { width: state.surface_config.width, height: state.surface_config.height, scale: state.scale() };
        let wants_capture = self.app.take_screenshot_request();
        let started = Instant::now();
        let frame = self.app.frame(state.logical_size());
        let built = Instant::now();
        let content = FrameContent { rects: frame.rects, texts: frame.texts, pictures: frame.pictures, clear: frame.clear };
        let Some(surface_texture) = acquire(&state.surface, &state.surface_config, (&state.gpu.device, &state.window)) else {
            return Ok(());
        };
        let acquired = Instant::now();
        let view = surface_texture.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(TARGET_FORMAT), ..Default::default() });
        state.renderer.render(&state.gpu, &view, &content, info)?;
        let drawn = Instant::now();
        state.gpu.queue.present(surface_texture);
        let shown = Instant::now();
        state.pacer.painted(shown);
        let micros = |from: Instant, to: Instant| (to - from).as_micros() as u64;
        let times = FrameTimes {
            build_us: micros(started, built),
            render_us: micros(built, shown),
            acquire_us: micros(built, acquired),
            stages: state.renderer.stages,
            present_us: micros(drawn, shown),
        };
        let png = wants_capture.then(|| capture(state, &content, info));
        show_composing(&state.window, self.app.caret(false));
        self.app.frame_presented(times);

        if let Some(png) = png {
            self.app.screenshot_ready(png);
        }

        self.redraw_dialog()
    }

    /// The user changed the colours of the system, which may have given
    /// the title bar those as well.
    fn on_theme(&mut self, light: bool) {
        let Some(state) = &mut self.state else {
            return;
        };

        match self.app.title_bar_light() {
            None => self.app.system_theme(light),
            Some(own) if own != light => state.light = None,
            Some(_) => {}
        }
    }

    pub(crate) fn on_key(&mut self, event: winit::event::KeyEvent) {
        let Some(state) = &mut self.state else {
            return;
        };
        let is_shift = matches!(event.logical_key, WinitKey::Named(NamedKey::Shift));

        if event.state == ElementState::Released {
            let tap = is_shift && std::mem::take(&mut state.shift_alone);

            if tap {
                self.send(InputEvent::ShiftTap);
            }

            return;
        }

        state.shift_alone = is_shift && !event.repeat;

        if let Some(press) = keys::key_press(&event, state.modifiers) {
            self.send(InputEvent::Key(press));
        }
    }

    fn on_mouse(&mut self, pressed: bool, button: winit::event::MouseButton) {
        let Some(state) = &mut self.state else {
            return;
        };
        let button = match button {
            winit::event::MouseButton::Left => MouseButton::Left,
            winit::event::MouseButton::Right => MouseButton::Right,
            winit::event::MouseButton::Middle => MouseButton::Middle,
            _ => return,
        };
        let position = state.cursor;
        state.shift_alone = false;

        if !pressed {
            self.send(InputEvent::MouseUp { position, button });
            return;
        }

        let clicks = state.clicks.register(position);
        let modifiers = keys::modifiers(state.modifiers);
        self.send(InputEvent::MouseDown { position, button, clicks, modifiers });
    }

    fn on_scroll(&mut self, delta: MouseScrollDelta) {
        let Some(state) = &self.state else {
            return;
        };
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (-x * 3.0, -y * 3.0),
            MouseScrollDelta::PixelDelta(pixels) => (-pixels.x as f32 / 20.0, -pixels.y as f32 / 20.0),
        };
        let held = keys::modifiers(state.modifiers);
        // Ctrl zooms; Shift turns the wheel sideways, where the system
        // did not do so itself.
        let event = match (held.ctrl, held.shift && dx == 0.0) {
            (true, _) => InputEvent::Zoom((-dy / 3.0).clamp(-3.0, 3.0)),
            (false, true) => InputEvent::Scroll { position: state.cursor, dx: dy, dy: 0.0 },
            (false, false) => InputEvent::Scroll { position: state.cursor, dx, dy },
        };
        self.send(event);
    }

    /// Text typed through an input method or a dead key.
    pub(crate) fn on_ime(&mut self, ime: Ime) {
        match ime {
            Ime::Preedit(text, _) => self.send(InputEvent::Compose(text)),
            Ime::Commit(text) => {
                self.send(InputEvent::Compose(String::new()));

                if let Some(first) = text.chars().next().filter(|first| !first.is_control()) {
                    self.send(InputEvent::Key(KeyPress { key: Key::Char(first), modifiers: Modifiers::NONE, text: Some(text) }));
                }
            }
            Ime::Enabled | Ime::Disabled => {}
        }
    }
}

/// Tells the system where the caret is, for the list of candidates of an
/// input method.
pub(crate) fn show_composing(window: &Window, caret: Option<Rect>) {
    if let Some(caret) = caret {
        window.set_ime_cursor_area(LogicalPosition::new(caret.x, caret.y), LogicalSize::new(caret.w.max(1.0), caret.h));
    }
}

fn capture(state: &mut WindowState, content: &FrameContent<'_>, info: FrameInfo) -> Result<Vec<u8>, String> {
    state.renderer.render_to_rgba(&state.gpu, content, info).and_then(|rgba| encode_png(&rgba, info.width, info.height)).map_err(|error| error.to_string())
}

/// Gets the next surface texture, reconfiguring when the surface is stale.
pub(crate) fn acquire(
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
    (device, window): (&wgpu::Device, &Window),
) -> Option<wgpu::SurfaceTexture> {
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(texture) => Some(texture),
        // Still a complete frame: show it, and match the surface before the next one.
        wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
            window.request_redraw();
            Some(texture)
        }
        wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => None,
        _ => {
            surface.configure(device, config);
            window.request_redraw();
            None
        }
    }
}

/// Where the pointer is reported once it has left the window.
pub(crate) const OUTSIDE: Point = Point { x: -1.0, y: -1.0 };

/// The events of the loop, once the application is loaded.
impl<A: WindowApp> Runner<A> {
    pub(crate) fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.user_event(event_loop, ());
        }
    }

    pub(crate) fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: ()) {
        self.wake_queued.store(false, Ordering::Release);

        if self.state.is_some() {
            self.app.wake();
        }

        self.after_event(event_loop);
    }

    pub(crate) fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(in_use) = self.focus.news(Instant::now()).filter(|_| !self.app.should_exit()) {
            self.send(InputEvent::Focus(in_use));
            self.after_event(event_loop);
        }

        let timer = self.app.next_timer().map(|delay| Instant::now() + delay);
        let frame = self.state.as_ref().and_then(|state| state.pacer.deadline());

        match timer.into_iter().chain(frame).chain(self.focus.deadline()).min() {
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    pub(crate) fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        // Losing the keyboard while it closes must not save anything.
        if self.app.should_exit() {
            return;
        }

        if let WindowEvent::Focused(focused) = &event {
            self.window_focused(id, *focused);
        }

        if self.is_dialog(id) {
            self.dialog_event(event_loop, event);
            return self.after_event(event_loop);
        }

        match event {
            WindowEvent::CloseRequested => self.app.close_requested(),
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw() {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Resized(size) => self.on_resize(size.width, size.height),
            WindowEvent::ThemeChanged(theme) => self.on_theme(theme == Theme::Light),
            WindowEvent::ScaleFactorChanged { .. } => self.on_scale_changed(),
            WindowEvent::ModifiersChanged(modifiers) => self.set_modifiers(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => self.on_key(event),
            WindowEvent::CursorMoved { position, .. } => self.on_cursor(position.x, position.y),
            WindowEvent::CursorLeft { .. } => self.send(InputEvent::MouseMove { position: OUTSIDE }),
            WindowEvent::MouseInput { state, button, .. } => self.on_mouse(state == ElementState::Pressed, button),
            WindowEvent::MouseWheel { delta, .. } => self.on_scroll(delta),
            WindowEvent::Ime(ime) => self.on_ime(ime),
            WindowEvent::DroppedFile(path) => self.send(InputEvent::DropFile(path.to_string_lossy().into_owned())),
            _ => {}
        }

        self.after_event(event_loop);
    }
}

impl<A: WindowApp> Runner<A> {
    fn on_resize(&mut self, width: u32, height: u32) {
        let Some(state) = &mut self.state else {
            return;
        };
        state.resize(width, height);
        let size = state.logical_size();
        state.window.request_redraw();
        self.send(InputEvent::Resize { width: size.x, height: size.y });
    }

    fn on_scale_changed(&mut self) {
        if let Some(state) = &self.state {
            let size = state.logical_size();
            state.window.request_redraw();
            self.send(InputEvent::Resize { width: size.x, height: size.y });
        }
    }

    pub(crate) fn set_modifiers(&mut self, modifiers: ModifiersState) {
        if let Some(state) = &mut self.state {
            state.modifiers = modifiers;
            self.send(InputEvent::Modifiers(keys::modifiers(modifiers)));
        }
    }

    fn on_cursor(&mut self, x: f64, y: f64) {
        let Some(state) = &mut self.state else {
            return;
        };
        let scale = state.scale();
        state.cursor = Point::new(x as f32 / scale, y as f32 / scale);
        let position = state.cursor;
        self.send(InputEvent::MouseMove { position });
    }
}
