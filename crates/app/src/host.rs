use crate::ide::Ide;
use aide_gfx::{run_window, DialogSpec, Frame, FrameTimes, GfxError, Offscreen, Say, SplashText, Waker, WindowApp, WindowConfig};
use aide_ui::{InputEvent, Point, TextMeasurer};
use std::rc::Rc;
use std::time::Duration;

type StartHook = Box<dyn FnOnce(&mut Ide, Waker)>;
type ExitHook = Box<dyn FnOnce(&mut Ide)>;

/// Adapts the IDE to the window loop.
pub struct WindowHost {
    ide: Ide,
    /// Runs once when the window exists, e.g. to start background servers.
    on_start: Option<StartHook>,
    /// Runs on every wake, before parked tool calls are polled.
    on_wake: Box<dyn FnMut(&mut Ide)>,
    /// Runs once when the window loop ends.
    on_exit: Option<ExitHook>,
}

impl WindowHost {
    pub fn new(ide: Ide) -> Self {
        Self { ide, on_start: None, on_wake: Box::new(|_| {}), on_exit: None }
    }

    pub fn on_start(mut self, hook: impl FnOnce(&mut Ide, Waker) + 'static) -> Self {
        self.on_start = Some(Box::new(hook));
        self
    }

    pub fn on_wake(mut self, hook: impl FnMut(&mut Ide) + 'static) -> Self {
        self.on_wake = Box::new(hook);
        self
    }

    pub fn on_exit(mut self, hook: impl FnOnce(&mut Ide) + 'static) -> Self {
        self.on_exit = Some(Box::new(hook));
        self
    }
}

impl Drop for WindowHost {
    fn drop(&mut self) {
        if let Some(hook) = self.on_exit.take() {
            hook(&mut self.ide);
        }
    }
}

impl WindowApp for WindowHost {
    fn start(&mut self, waker: Waker, measurer: Rc<dyn TextMeasurer>) {
        self.ide.measurer = measurer;
        self.ide.apply_appearance();
        self.ide.waker = waker.clone();
        // With a window on screen, dialogs get a window of their own.
        self.ide.modals.detached = true;
        self.ide.dev_mark("window_ready");

        if let Some(hook) = self.on_start.take() {
            hook(&mut self.ide, waker);
        }
    }

    fn input(&mut self, event: InputEvent) {
        self.ide.handle_input(event);
        self.ide.tick();
    }

    fn wake(&mut self) {
        (self.on_wake)(&mut self.ide);
        self.ide.tick();
    }

    fn take_redraw(&mut self) -> bool {
        self.ide.take_redraw()
    }

    fn frame(&mut self, size: Point) -> Frame<'_> {
        self.ide.size = size;

        // A screenshot shows the dialog too, drawn inside the window.
        match self.ide.screenshot_waiters.is_empty() {
            true => self.ide.paint(),
            false => self.ide.paint_whole(),
        }

        Frame { rects: &self.ide.scene.rects, texts: &self.ide.scene.texts, pictures: &self.ide.scene.pictures, clear: self.ide.theme.editor_bg }
    }

    fn pointer(&self) -> aide_gfx::Pointer {
        self.ide.pointer_shape()
    }

    fn caret(&self, dialog: bool) -> Option<aide_ui::Rect> {
        if dialog {
            self.ide.modals.surface.scene.caret
        } else {
            self.ide.scene.caret
        }
    }

    fn frame_presented(&mut self, times: FrameTimes) {
        self.ide.frame_presented(times);
    }

    fn dialog(&self) -> Option<DialogSpec> {
        self.ide.dialog_spec().map(|(title, size)| DialogSpec { title, size })
    }

    fn dialog_frame(&mut self, size: Point) -> Frame<'_> {
        self.ide.modals.surface.size = size;
        self.ide.paint_dialog();
        let scene = &self.ide.modals.surface.scene;
        Frame { rects: &scene.rects, texts: &scene.texts, pictures: &scene.pictures, clear: self.ide.theme.popup_bg }
    }

    fn dialog_input(&mut self, event: InputEvent) {
        self.ide.dialog_input(event);
        self.ide.tick();
    }

    fn dialog_closed(&mut self) {
        self.ide.close_dialog();
    }

    fn title(&self) -> String {
        match &self.ide.workspace {
            Some(workspace) => format!("{} \u{2013} AIDE", aide_workspace::file_name_of(&workspace.root)),
            None => "AIDE".to_string(),
        }
    }

    fn title_bar_light(&self) -> Option<bool> {
        self.ide.title_bar_light()
    }

    fn system_theme(&mut self, light: bool) {
        self.ide.system_theme(light);
    }

    fn calls_user(&self) -> bool {
        self.ide.calls_the_user()
    }

    fn close_requested(&mut self) {
        self.ide.request_exit();
    }

    fn should_exit(&self) -> bool {
        self.ide.should_exit()
    }

    fn next_timer(&self) -> Option<Duration> {
        Some(self.ide.next_wake())
    }

    fn take_screenshot_request(&mut self) -> bool {
        !self.ide.screenshot_waiters.is_empty()
    }

    fn screenshot_ready(&mut self, png: Result<Vec<u8>, String>) {
        for waiter in std::mem::take(&mut self.ide.screenshot_waiters) {
            waiter(png.clone());
        }

        self.ide.tick();
    }
}

/// The large picture of the application that macOS shows in the Dock.
#[cfg(target_os = "macos")]
fn dock_png() -> Option<&'static [u8]> {
    Some(include_bytes!("../../../assets/aide.png").as_slice())
}

#[cfg(not(target_os = "macos"))]
fn dock_png() -> Option<&'static [u8]> {
    None
}

const SPLASH: SplashText = SplashText { name: "AIDE", about: "Native IDE for Rust, Go and C", version: crate::VERSION };

/// Shows the splash window while `load` makes the IDE, then opens its
/// window and blocks until it closes.
pub fn run_windowed(load: impl FnOnce(Say) -> WindowHost + 'static, size: Point) -> Result<(), GfxError> {
    let icon_png = Some(include_bytes!("../../../assets/aide-64.png").as_slice());
    let (title, width, height) = ("AIDE".to_string(), f64::from(size.x), f64::from(size.y));
    run_window(WindowConfig { title, width, height, icon_png, dock_png: dock_png(), splash: SPLASH }, load)
}

/// Runs the IDE without a window; frames are rendered only for screenshots.
pub struct HeadlessHost {
    pub ide: Ide,
    offscreen: Offscreen,
}

impl HeadlessHost {
    pub fn new(mut ide: Ide, size: Point) -> Result<Self, GfxError> {
        let offscreen = Offscreen::new()?;
        ide.measurer = offscreen.measurer();
        ide.apply_appearance();
        ide.size = size;
        Ok(Self { ide, offscreen })
    }

    /// Paints the current state and returns it as a PNG.
    pub fn screenshot(&mut self) -> Result<Vec<u8>, GfxError> {
        self.ide.paint();
        let frame = Frame { rects: &self.ide.scene.rects, texts: &self.ide.scene.texts, pictures: &self.ide.scene.pictures, clear: self.ide.theme.editor_bg };
        self.offscreen.capture_png(&frame, self.ide.size)
    }

    /// Advances parked tool calls, serving any screenshot they wait for.
    pub fn pump(&mut self) {
        self.ide.tick();

        // A benchmark of developer mode gets its frames here: painted,
        // not drawn, as there is no window.
        while self.ide.os.dev.bench_running() {
            let started = self.ide.services.clock.now_us();
            self.ide.paint();
            let build = self.ide.services.clock.now_us().saturating_sub(started);
            self.ide.frame_presented(FrameTimes { build_us: build, ..Default::default() });
        }

        if !self.ide.screenshot_waiters.is_empty() {
            let png = self.screenshot().map_err(|error| error.to_string());

            for waiter in std::mem::take(&mut self.ide.screenshot_waiters) {
                waiter(png.clone());
            }

            self.ide.tick();
        }
    }
}
