//! Stopping when the program panics or throws, without a breakpoint:
//! what the adapters are asked for, and showing the user's own code
//! instead of the runtime's when it happens.

use crate::ide::Ide;
use aide_dap::{DebugSession, ExceptionStops, Frame};

/// When a panic or an exception stops the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Exceptions {
    /// Those nothing recovers from (every panic, in Rust).
    #[default]
    Uncaught,
    /// Every one, also those the program handles.
    All,
    Off,
}

impl Exceptions {
    pub const ALL: [Exceptions; 3] = [Exceptions::Uncaught, Exceptions::All, Exceptions::Off];

    /// The word in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            Exceptions::Uncaught => "uncaught",
            Exceptions::All => "all",
            Exceptions::Off => "off",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }

    /// The functions a panic runs through, and the kinds of exceptions by
    /// the names the adapters have for them.
    fn stops(self) -> ExceptionStops {
        match self {
            Exceptions::Uncaught => ExceptionStops { functions: &["rust_panic"], filters: &["unrecovered-panic", "runtime-fatal-throw"] },
            Exceptions::All => {
                ExceptionStops { functions: &["rust_panic", "runtime.gopanic"], filters: &["runtime-fatal-throw", "cpp_throw", "objc_throw", "throw"] }
            }
            Exceptions::Off => ExceptionStops::default(),
        }
    }
}

/// Whether `frame` is where a panic ends up.
fn is_panic(frame: &Frame) -> bool {
    ["rust_panic", "runtime.gopanic", "runtime.fatalpanic"].iter().any(|name| frame.name.trim_end_matches("()").ends_with(name))
}

/// The words of the last panic in the program's output, as Rust prints
/// them: on the line after the place.
fn panic_message(console: &[String]) -> Option<&str> {
    let place = console.iter().rposition(|line| line.contains(" panicked at "))?;
    console.get(place + 1).map(|line| line.trim()).filter(|line| !line.is_empty())
}

impl Ide {
    /// The choice in effect.
    pub(crate) fn exceptions(&self) -> Exceptions {
        self.settings.user.debug.exceptions.as_deref().and_then(Exceptions::named).unwrap_or_default()
    }

    /// Asks the adapter to stop at panics and exceptions as chosen.
    pub(crate) fn send_exception_stops(&mut self) {
        let stops = self.exceptions().stops();
        self.with_session(|session: &mut DebugSession| session.stop_at_exceptions(&stops));
    }

    /// Chooses when panics and exceptions stop the program, also the one
    /// that is being debugged.
    pub fn set_exceptions(&mut self, choice: Exceptions) -> Result<(), String> {
        self.settings.user.debug.exceptions = Some(choice.name().to_string());
        self.send_exception_stops();
        self.set_status(match choice {
            Exceptions::Uncaught => "The program stops at panics and exceptions nothing catches",
            Exceptions::All => "The program stops at every panic and exception",
            Exceptions::Off => "The program does not stop at panics and exceptions",
        });
        self.request_redraw();
        self.save_user_settings()
    }

    /// The frame to show after a stop: the one that stopped, or the
    /// nearest of the project when it stopped inside a runtime or library.
    pub(super) fn frame_to_show(&self, frames: &[Frame]) -> Option<usize> {
        let with_source = frames.iter().position(|frame| frame.path.is_some());
        let stop = self.debug.stop.as_ref()?;
        let inside = frames.first().is_some_and(is_panic) || matches!(stop.reason.as_str(), "exception" | "pause");
        let there = |frame: &Frame| frame.path.as_deref().is_some_and(|path| self.services.fs.is_file(path));

        if !inside && frames.first().is_none_or(there) {
            return with_source;
        }

        let root = self.workspace.as_ref().map(|workspace| format!("{}/", workspace.root));
        let ours = |frame: &Frame| root.as_ref().zip(frame.path.as_ref()).is_some_and(|(root, path)| path.starts_with(root.as_str()));
        frames.iter().position(ours).or_else(|| frames.iter().position(there)).or(with_source)
    }

    /// Says what panicked, where the adapter only knows of a breakpoint.
    pub(super) fn describe_panic(&mut self) {
        let debug = &mut self.debug;
        let Some(stop) = debug.stop.as_mut().filter(|_| debug.frames.first().is_some_and(is_panic)) else {
            return;
        };

        if stop.reason != "exception" {
            stop.reason = "panic".to_string();
            stop.description = panic_message(&debug.console).map_or_else(|| "panic".to_string(), |message| format!("panic: {message}"));
        }

        let text = format!("Paused: {}", stop.description);
        self.set_status(text);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{event, respond};
    use super::*;
    use serde_json::{json, Value};

    /// A program that panicked in `main` of the project.
    fn panicked(ide: &mut Ide) {
        event(
            ide,
            "output",
            json!({ "category": "stderr", "output": "\nthread 'main' (1) panicked at src/main.rs:2:5:\nindex out of bounds: the len is 2\n" }),
        );
        event(ide, "stopped", json!({ "reason": "breakpoint", "threadId": 7, "description": "breakpoint 1.1" }));
    }

    #[test]
    fn a_panic_shows_the_line_of_the_project_and_its_message() {
        let mut ide = super::super::test_support::ide();
        ide.open_folder("/w").unwrap();
        respond(&mut ide, 1, json!({ "supportsFunctionBreakpoints": true }));
        event(&mut ide, "initialized", Value::Null);
        panicked(&mut ide);
        let library = json!({ "path": "/rustc/abc/library/std/src/panicking.rs" });
        let frames = json!({ "stackFrames": [
            { "id": 1, "name": "void std::panicking::rust_panic()", "source": library, "line": 882 },
            { "id": 2, "name": "main", "source": { "path": "/w/main.c" }, "line": 2 },
        ] });
        respond(&mut ide, 6, frames);
        assert_eq!((ide.debug.frame, ide.debug.execution_point().unwrap().line), (1, 2));
        assert_eq!(ide.debug_status(), "Paused in main: panic: index out of bounds: the len is 2");
    }

    #[test]
    fn a_breakpoint_in_a_library_still_shows_the_library() {
        let mut ide = super::super::test_support::paused();
        ide.open_folder("/w").unwrap();
        let frame = |path: &str| Frame { id: 1, name: "f".into(), path: Some(path.into()), line: 1, column: 1, instruction: None };
        assert_eq!(ide.frame_to_show(&[frame("/w/main.c"), frame("/w/other.c")]), Some(0));
        assert_eq!(ide.frame_to_show(&[frame("/gone.c"), frame("/w/main.c")]), Some(1), "a source that is not here shows nothing");
        ide.debug.stop.as_mut().unwrap().reason = "exception".into();
        assert_eq!(ide.frame_to_show(&[frame("/lib/throw.cpp"), frame("/w/main.c")]), Some(1));
        assert_eq!(ide.frame_to_show(&[]), None);
    }

    #[test]
    fn a_pause_on_windows_shows_the_first_thread() {
        let mut ide = super::super::test_support::paused();
        event(&mut ide, "stopped", json!({ "reason": "exception", "threadId": 9, "description": "Exception 0x80000003 encountered at address 0x7f" }));
        respond(&mut ide, 9, json!({ "threads": [{ "id": 7, "name": "main" }, { "id": 9, "name": "" }] }));
        respond(&mut ide, 10, json!({ "stackFrames": [{ "id": 1, "name": "DbgBreakPoint", "line": 0 }] }));
        respond(&mut ide, 11, json!({ "stackFrames": [{ "id": 2, "name": "main", "source": { "path": "/w/main.c" }, "line": 2 }] }));
        assert_eq!((ide.debug_thread_name().as_deref(), ide.debug_status().as_str()), (Some("main"), "Paused in main: paused"));
    }

    #[test]
    fn the_first_thread_is_known_by_its_number_not_its_place_in_the_list() {
        let mut ide = super::super::test_support::paused();
        event(&mut ide, "stopped", json!({ "reason": "exception", "threadId": 9, "description": "Exception 0x80000003 encountered" }));
        let threads = [json!({ "id": 5, "name": "Thread 2" }), json!({ "id": 7, "name": "Thread 1" }), json!({ "id": 9, "name": "Thread 3" })];
        respond(&mut ide, 9, json!({ "threads": threads }));
        respond(&mut ide, 10, json!({ "stackFrames": [] }));
        assert_eq!(ide.debug_thread_name().as_deref(), Some("Thread 1"));
    }

    #[test]
    fn the_choice_is_saved() {
        let mut ide = super::super::test_support::ide();
        assert_eq!(ide.exceptions(), Exceptions::Uncaught);
        ide.set_exceptions(Exceptions::Off).unwrap();
        assert_eq!(ide.exceptions(), Exceptions::Off);
        assert!(ide.services.fs.read_to_string("/user/settings.toml").unwrap().contains("exceptions = \"off\""));
        assert_eq!(Exceptions::named("sometimes"), None);
    }
}
