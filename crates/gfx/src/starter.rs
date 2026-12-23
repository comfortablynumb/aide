//! Start-up of the window loop: the splash window comes first, the
//! application loads while it is shown, and the main window replaces it
//! with its first frame already painted.

use crate::error::GfxError;
use crate::fonts::{Fonts, SharedFonts};
use crate::gpu::{open_first, Gpu};
use crate::splash_window::SplashWindow;
use crate::window::{Runner, Waker, WindowApp, WindowConfig, WindowState};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// Tells the user, on the splash window, what is being loaded.
pub type Say = Rc<dyn Fn(&str)>;

type Load<A> = Box<dyn FnOnce(Say) -> A>;
type SharedSplash = Rc<RefCell<Option<SplashWindow>>>;
pub(crate) type OpenedGpu = (Gpu, wgpu::Surface<'static>);

/// What there is while the application loads.
struct Opening {
    splash: SharedSplash,
    fonts: SharedFonts,
    window: Arc<Window>,
    /// The graphics card being opened for `window` on a thread, where
    /// that can be done.
    gpu: Option<std::thread::JoinHandle<Result<OpenedGpu, GfxError>>>,
}

struct Starter<A: WindowApp> {
    config: WindowConfig,
    load: Option<Load<A>>,
    waker: Waker,
    wake_queued: Arc<AtomicBool>,
    opening: Option<Opening>,
    /// Set once the application is loaded: the loop is its own.
    runner: Option<Runner<A>>,
    error: Option<GfxError>,
}

/// Shows the splash window, loads the application with `load`, opens its
/// window and runs until the app asks to exit.
pub fn run_window<A: WindowApp>(config: WindowConfig, load: impl FnOnce(Say) -> A + 'static) -> Result<(), GfxError> {
    let event_loop = EventLoop::<()>::with_user_event().build().map_err(|error| GfxError::Window(error.to_string()))?;
    let proxy = event_loop.create_proxy();
    let wake_queued = Arc::new(AtomicBool::new(false));
    let queued = wake_queued.clone();
    // Background work wakes the loop very often (every line a language
    // server prints); one queued wake-up stands for all of them.
    let waker: Waker = Arc::new(move || {
        if !queued.swap(true, Ordering::AcqRel) {
            let _ = proxy.send_event(());
        }
    });
    let mut starter = Starter { config, load: Some(Box::new(load)), waker, wake_queued, opening: None, runner: None, error: None };
    event_loop.run_app(&mut starter).map_err(|error| GfxError::Window(error.to_string()))?;

    match starter.error.or(starter.runner.and_then(|runner| runner.error)) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl<A: WindowApp> Starter<A> {
    fn open(&self, event_loop: &ActiveEventLoop) -> Result<Opening, GfxError> {
        let fonts = Fonts::load();
        let splash = SplashWindow::open(event_loop, (&self.config.splash, self.config.dock_or_icon()), fonts.clone())?;
        let window = crate::window::hidden_window(event_loop, &self.config)?;
        let gpu = crate::gpu::open_on_a_thread(event_loop, &window);
        Ok(Opening { splash: Rc::new(RefCell::new(Some(splash))), fonts, window, gpu })
    }

    /// Loads the application and puts its window in place of the splash.
    fn load(&mut self, event_loop: &ActiveEventLoop) -> Result<(), GfxError> {
        let (Some(opening), Some(load)) = (self.opening.take(), self.load.take()) else {
            return Ok(());
        };
        let shown = opening.splash.clone();
        let say: Say = Rc::new(move |note| {
            if let Some(splash) = shown.borrow_mut().as_mut() {
                splash.say(note);
            }
        });
        let app = load(say.clone());
        say("Opening the window\u{2026}");
        // Kept until the main window is on screen.
        let (_splash_window, splash_gpu) = opening.splash.borrow_mut().take().map(SplashWindow::finish).unzip();
        let state = WindowState::new(&self.config, (opening.window, opening.fonts), |window| match opening.gpu {
            Some(thread) => thread.join().unwrap_or_else(|_| Err(GfxError::Window("the graphics driver failed".to_string()))),
            None => gpu_for(event_loop, window, splash_gpu.flatten()),
        })?;
        let mut runner = Runner::new(app, state, (self.waker.clone(), self.wake_queued.clone()));
        runner.begin(event_loop);
        self.runner = Some(runner);
        Ok(())
    }

    fn check(&mut self, event_loop: &ActiveEventLoop, result: Result<(), GfxError>) {
        if let Err(error) = result {
            self.error = Some(error);
            event_loop.exit();
        }
    }
}

/// The graphics card for the main window: the one the splash window used,
/// or a new one.
fn gpu_for(event_loop: &ActiveEventLoop, window: &Arc<Window>, opened: Option<Gpu>) -> Result<OpenedGpu, GfxError> {
    match opened {
        Some(gpu) => {
            let surface = gpu.instance.create_surface(window.clone()).map_err(|error| GfxError::Window(error.to_string()))?;
            Ok((gpu, surface))
        }
        None => open_first(|backends| crate::gpu::open_for(event_loop, window, backends)),
    }
}

impl<A: WindowApp> ApplicationHandler<()> for Starter<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.opening.is_some() || self.runner.is_some() {
            return;
        }

        let opened = self.open(event_loop).map(|opening| self.opening = Some(opening));
        self.check(event_loop, opened);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if let Some(runner) = &mut self.runner {
            runner.new_events(event_loop, cause);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: ()) {
        if let Some(runner) = &mut self.runner {
            return runner.user_event(event_loop, event);
        }

        self.wake_queued.store(false, Ordering::Release);
        let loaded = self.load(event_loop);
        self.check(event_loop, loaded);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(runner) = &mut self.runner {
            runner.about_to_wait(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(runner) = &mut self.runner {
            return runner.window_event(event_loop, id, event);
        }

        let Some(opening) = &self.opening else {
            return;
        };

        // The system has the splash window on screen when it asks to
        // paint it: loading, which blocks this thread, starts then.
        if let (WindowEvent::RedrawRequested, Some(splash)) = (event, opening.splash.borrow_mut().as_mut()) {
            if splash.id() == id {
                splash.paint();
                (self.waker)();
            }
        }
    }
}
