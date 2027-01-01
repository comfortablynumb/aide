//! The dialog window: a second operating system window, owned by the main
//! one, that shows the app's dialog or popup. It has the system's title
//! bar, so it is moved like any window, also outside the main window.

use crate::error::GfxError;
use crate::renderer::{FrameContent, FrameInfo, TARGET_FORMAT};
use crate::window::{acquire, show_composing, surface_configuration, ClickTracker, Runner, WindowApp, WindowState, OUTSIDE};
use aide_ui::{InputEvent, MouseButton, Point};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowButtons, WindowId};

/// What the app wants shown in the dialog window.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogSpec {
    pub title: String,
    /// Size of the content in logical pixels.
    pub size: Point,
}

pub(crate) struct DialogWindow {
    pub(crate) window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    cursor: Point,
    clicks: ClickTracker,
    spec: DialogSpec,
    visible: bool,
}

/// Ties the dialog to the main window: it stays above it, is minimised
/// with it and has no taskbar button of its own.
#[cfg(windows)]
fn owned_by(attributes: WindowAttributes, owner: &Window) -> WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match owner.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => attributes.with_owner_window(handle.hwnd.get()).with_skip_taskbar(true),
        _ => attributes,
    }
}

/// Other systems have no owner windows in winit: the dialog floats above
/// all windows instead, while the app is the one in use (see `float`).
#[cfg(not(windows))]
fn owned_by(attributes: WindowAttributes, _owner: &Window) -> WindowAttributes {
    attributes.with_window_level(winit::window::WindowLevel::AlwaysOnTop)
}

/// How long no window of the app has to be without the keyboard for the
/// app to be out of use: on the way from one of its windows to another
/// none has it for a moment.
const ON_THE_WAY: Duration = Duration::from_millis(150);

/// Which of the app's windows have the keyboard. Nothing is known, and
/// nothing said, until the system tells it of one of them.
#[derive(Default)]
pub(crate) struct AppFocus {
    main: bool,
    dialog: bool,
    /// When the last of them lost it.
    left: Option<Instant>,
    /// What the app was told last.
    told: Option<bool>,
}

impl AppFocus {
    fn in_use(&self) -> bool {
        self.main || self.dialog
    }

    fn set(&mut self, is_dialog: bool, focused: bool, now: Instant) {
        match is_dialog {
            true => self.dialog = focused,
            false => self.main = focused,
        }

        self.left = match self.in_use() {
            true => None,
            false => self.left.or(Some(now)),
        };
    }

    /// Whether the app came into use or went out of it.
    pub(crate) fn news(&mut self, now: Instant) -> Option<bool> {
        let in_use = match self.left {
            Some(left) if now >= left + ON_THE_WAY => false,
            None if self.in_use() => true,
            _ => return None,
        };
        (self.told.replace(in_use) != Some(in_use)).then_some(in_use)
    }

    /// When to ask for news again, if nothing happens until then.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.left.filter(|_| self.told != Some(false)).map(|left| left + ON_THE_WAY)
    }
}

impl DialogWindow {
    /// Where the system has no owner windows the dialog floats above
    /// every window: it does so only while the app is in use, so that
    /// it does not cover the windows of another app one switches to.
    #[cfg(not(windows))]
    fn float(&self, in_use: bool) {
        use winit::window::WindowLevel;
        self.window.set_window_level(if in_use { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
    }

    /// An owned window already stays above its owner only.
    #[cfg(windows)]
    fn float(&self, _in_use: bool) {}

    fn open(event_loop: &ActiveEventLoop, main: &WindowState, spec: DialogSpec) -> Result<Self, GfxError> {
        let size = LogicalSize::new(f64::from(spec.size.x), f64::from(spec.size.y));
        let attributes = Window::default_attributes().with_title(&spec.title).with_inner_size(size).with_resizable(false).with_visible(false);
        let attributes = attributes.with_theme(main.window.theme());
        let attributes = owned_by(attributes.with_enabled_buttons(WindowButtons::CLOSE), &main.window);
        let window = Arc::new(event_loop.create_window(attributes).map_err(|error| GfxError::Window(error.to_string()))?);
        window.set_ime_allowed(true);
        let surface = main.gpu.instance.create_surface(window.clone()).map_err(|error| GfxError::Window(error.to_string()))?;
        let size = window.inner_size();
        let surface_config = surface_configuration(&surface, &main.gpu, (size.width.max(1), size.height.max(1)))?;
        surface.configure(&main.gpu.device, &surface_config);
        let mut dialog = Self { window, surface, surface_config, cursor: Point::default(), clicks: ClickTracker::default(), spec, visible: false };
        dialog.show(main, None);
        Ok(dialog)
    }

    /// Puts the dialog over the upper middle of the main window.
    fn center_on(&self, main: &Window) {
        let (Ok(origin), outer, own) = (main.outer_position(), main.outer_size(), self.window.outer_size()) else {
            return;
        };
        let x = origin.x + (outer.width as i32 - own.width as i32) / 2;
        let y = origin.y + ((outer.height as i32 - own.height as i32) / 3).max(40);
        self.window.set_outer_position(PhysicalPosition::new(x, y));
    }

    /// Shows the dialog, with a new title and size when given. Runs after
    /// every event, so it asks for a repaint only when it changed
    /// something: a repaint is an event too. What the app changes inside
    /// the dialog is painted together with the main window.
    fn show(&mut self, main: &WindowState, spec: Option<DialogSpec>) {
        let theme = main.window.theme();

        if theme.is_some() && self.window.theme() != theme {
            self.window.set_theme(theme);
        }

        if let Some(spec) = spec.filter(|spec| *spec != self.spec) {
            self.window.set_title(&spec.title);
            let _ = self.window.request_inner_size(LogicalSize::new(f64::from(spec.size.x), f64::from(spec.size.y)));
            self.spec = spec;
            self.window.request_redraw();
        }

        if !self.visible {
            self.center_on(&main.window);
            self.window.set_visible(true);
            self.window.focus_window();
            self.visible = true;
            self.window.request_redraw();
        }
    }

    fn hide(&mut self, main: &Window) {
        if self.visible {
            self.window.set_visible(false);
            self.visible = false;
            main.focus_window();
        }
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }
}

impl<A: WindowApp> Runner<A> {
    pub(crate) fn is_dialog(&self, id: WindowId) -> bool {
        self.dialog.as_ref().is_some_and(|dialog| dialog.window.id() == id)
    }

    /// One of the app's windows got or lost the keyboard: the dialog
    /// floats above other windows only while one of them has it.
    pub(crate) fn window_focused(&mut self, id: WindowId, focused: bool) {
        self.focus.set(self.is_dialog(id), focused, Instant::now());

        if let Some(dialog) = &self.dialog {
            dialog.float(self.focus.in_use());
        }
    }

    /// Opens, updates or hides the dialog window to match what the app
    /// wants shown. The window is kept while hidden, so that it comes
    /// back at once.
    pub(crate) fn sync_dialog(&mut self, event_loop: &ActiveEventLoop) {
        let Some(main) = &self.state else {
            return;
        };

        match (self.app.dialog(), &mut self.dialog) {
            (None, Some(dialog)) => dialog.hide(&main.window),
            (None, None) => {}
            (Some(spec), Some(dialog)) => dialog.show(main, Some(spec)),
            (Some(spec), None) => match DialogWindow::open(event_loop, main, spec) {
                Ok(dialog) => self.dialog = Some(dialog),
                Err(error) => self.fail(event_loop, error),
            },
        }
    }

    pub(crate) fn redraw_dialog(&mut self) -> Result<(), GfxError> {
        let (Some(main), Some(dialog)) = (&mut self.state, self.dialog.as_mut().filter(|dialog| dialog.visible)) else {
            return Ok(());
        };
        let (width, height, scale) = (dialog.surface_config.width, dialog.surface_config.height, dialog.scale());
        let frame = self.app.dialog_frame(Point::new(width as f32 / scale, height as f32 / scale));
        let content = FrameContent { rects: frame.rects, texts: frame.texts, pictures: frame.pictures, clear: frame.clear };
        let Some(texture) = acquire(&dialog.surface, &dialog.surface_config, (&main.gpu.device, &dialog.window)) else {
            return Ok(());
        };
        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(TARGET_FORMAT), ..Default::default() });
        main.renderer.render(&main.gpu, &view, &content, FrameInfo { width, height, scale })?;
        main.gpu.queue.present(texture);
        show_composing(&dialog.window, self.app.caret(true));
        Ok(())
    }

    fn dialog_mouse(&mut self, pressed: bool, button: winit::event::MouseButton) {
        let (Some(dialog), Some(main)) = (&mut self.dialog, &self.state) else {
            return;
        };
        let button = match button {
            winit::event::MouseButton::Left => MouseButton::Left,
            winit::event::MouseButton::Right => MouseButton::Right,
            _ => return,
        };
        let position = dialog.cursor;
        let event = match pressed {
            true => InputEvent::MouseDown { position, button, clicks: dialog.clicks.register(position), modifiers: crate::keys::modifiers(main.modifiers) },
            false => InputEvent::MouseUp { position, button },
        };
        self.app.dialog_input(event);
    }

    fn dialog_cursor(&mut self, position: Option<PhysicalPosition<f64>>) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let scale = dialog.scale();
        dialog.cursor = position.map_or(OUTSIDE, |position| Point::new(position.x as f32 / scale, position.y as f32 / scale));
        let position = dialog.cursor;
        self.app.dialog_input(InputEvent::MouseMove { position });
    }

    fn dialog_resized(&mut self, width: u32, height: u32) {
        if let (Some(dialog), Some(main)) = (&mut self.dialog, &self.state) {
            dialog.surface_config.width = width.max(1);
            dialog.surface_config.height = height.max(1);
            dialog.surface.configure(&main.gpu.device, &dialog.surface_config);
            dialog.window.request_redraw();
        }
    }

    /// An event of the dialog window. Keys go to the app like those of
    /// the main window: the app knows a dialog is open.
    pub(crate) fn dialog_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.app.dialog_closed(),
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw_dialog() {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::Resized(size) => self.dialog_resized(size.width, size.height),
            WindowEvent::ModifiersChanged(modifiers) => self.set_modifiers(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => self.on_key(event),
            WindowEvent::Ime(ime) => self.on_ime(ime),
            WindowEvent::CursorMoved { position, .. } => self.dialog_cursor(Some(position)),
            WindowEvent::CursorLeft { .. } => self.dialog_cursor(None),
            WindowEvent::MouseInput { state, button, .. } => self.dialog_mouse(state == ElementState::Pressed, button),
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.0,
                    MouseScrollDelta::PixelDelta(pixels) => -pixels.y as f32 / 20.0,
                };
                let position = self.dialog.as_ref().map_or(OUTSIDE, |dialog| dialog.cursor);
                self.app.dialog_input(InputEvent::Scroll { position, dx: 0.0, dy });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: bool = false;
    const DIALOG: bool = true;

    #[test]
    fn a_dialog_of_the_app_does_not_take_it_out_of_use() {
        let (mut focus, start) = (AppFocus::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!((focus.news(at(0)), focus.deadline()), (None, None), "nothing is known yet");
        focus.set(MAIN, true, at(0));
        assert_eq!((focus.news(at(0)), focus.news(at(1))), (Some(true), None), "told once");
        focus.set(MAIN, false, at(10));
        assert_eq!((focus.news(at(10)), focus.deadline()), (None, Some(at(160))));
        focus.set(DIALOG, true, at(20));
        assert_eq!((focus.news(at(500)), focus.deadline()), (None, None));
    }

    #[test]
    fn another_program_takes_it_out_of_use_and_either_window_brings_it_back() {
        let (mut focus, start) = (AppFocus::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        focus.set(MAIN, true, at(0));
        focus.news(at(0));
        focus.set(MAIN, false, at(10));
        // The system says it twice: the first counts.
        focus.set(DIALOG, false, at(100));
        assert_eq!((focus.news(at(159)), focus.news(at(160)), focus.deadline()), (None, Some(false), None));
        focus.set(DIALOG, true, at(900));
        assert_eq!((focus.news(at(900)), focus.in_use()), (Some(true), true));
    }
}
