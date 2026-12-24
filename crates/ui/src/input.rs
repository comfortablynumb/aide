use crate::geometry::Point;

/// A key independent of layout details. Letters are lower-case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Delete,
    Escape,
    Space,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    F(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Modifiers {
    pub const NONE: Modifiers = Modifiers { ctrl: false, shift: false, alt: false, meta: false };
    pub const CTRL: Modifiers = Modifiers { ctrl: true, shift: false, alt: false, meta: false };
    pub const SHIFT: Modifiers = Modifiers { ctrl: false, shift: true, alt: false, meta: false };
    pub const ALT: Modifiers = Modifiers { ctrl: false, shift: false, alt: true, meta: false };

    /// True when a command modifier is held, so the key is not plain typing.
    pub fn is_command(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }
}

/// A key going down, with the text it would type (if any).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub modifiers: Modifiers,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// Platform-neutral input, produced by the window backend or by agents.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    Key(KeyPress),
    /// Shift pressed and released alone (used for Shift Shift).
    ShiftTap,
    MouseDown {
        position: Point,
        button: MouseButton,
        clicks: u8,
        modifiers: Modifiers,
    },
    MouseUp {
        position: Point,
        button: MouseButton,
    },
    MouseMove {
        position: Point,
    },
    /// Scroll amount in lines; positive `dy` scrolls content down.
    Scroll {
        position: Point,
        dx: f32,
        dy: f32,
    },
    Resize {
        width: f32,
        height: f32,
    },
    Focus(bool),
    /// The modifier keys held now, sent when that changes.
    Modifiers(Modifiers),
    /// The wheel turned with Ctrl (Cmd) held: steps, positive for larger.
    Zoom(f32),
    /// A file or folder was dropped on the window: its path.
    DropFile(String),
    /// Text that is being composed (a dead key, an input method) and not
    /// typed yet; empty when it ends.
    Compose(String),
}
