use aide_ui::{Key, KeyPress, Modifiers};
use winit::event::KeyEvent;
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// Whether shortcuts are pressed with Command, as on a Mac.
const MAC: bool = cfg!(target_os = "macos");

pub(crate) fn modifiers(state: ModifiersState) -> Modifiers {
    neutral(Modifiers { ctrl: state.control_key(), shift: state.shift_key(), alt: state.alt_key(), meta: state.super_key() }, MAC)
}

/// A key held down repeats. A Mac shows a list of accents instead, unless
/// the application asks for repeats; what the user set wins.
#[cfg(target_os = "macos")]
pub(crate) fn repeat_held_keys() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    // SAFETY: plain messages to Foundation. The strings are nul-terminated
    // constants, and the defaults copy what is registered.
    unsafe {
        let key: *mut AnyObject = msg_send![class!(NSString), stringWithUTF8String: c"ApplePressAndHoldEnabled".as_ptr()];
        let no: *mut AnyObject = msg_send![class!(NSNumber), numberWithBool: false];
        let values: *mut AnyObject = msg_send![class!(NSDictionary), dictionaryWithObject: no, forKey: key];
        let defaults: *mut AnyObject = msg_send![class!(NSUserDefaults), standardUserDefaults];
        let _: () = msg_send![defaults, registerDefaults: values];
    }
}

/// Elsewhere keys repeat anyway.
#[cfg(not(target_os = "macos"))]
pub(crate) fn repeat_held_keys() {}

/// The modifiers as the keymaps name them. They are written with Ctrl;
/// on a Mac Command stands for it (Cmd+C copies), and Control still does.
fn neutral(held: Modifiers, mac: bool) -> Modifiers {
    match mac {
        true => Modifiers { ctrl: held.ctrl || held.meta, meta: false, ..held },
        false => held,
    }
}

/// Whether a key pressed with `modifiers` types its text instead of
/// being a shortcut only. Ctrl+Alt together is AltGr on Windows layouts,
/// and on a Mac Option types the third character of a key (`@`, `[`, `{`
/// on many layouts).
fn types_text(modifiers: Modifiers, mac: bool) -> bool {
    let altgr = modifiers.ctrl && modifiers.alt && !mac;
    let option = mac && modifiers.alt && !modifiers.ctrl;
    altgr || option || !(modifiers.ctrl || modifiers.alt || modifiers.meta)
}

/// Translates a winit key-down into the platform-neutral form.
pub(crate) fn key_press(event: &KeyEvent, state: ModifiersState) -> Option<KeyPress> {
    let modifiers = modifiers(state);
    // On a Mac Option changes the character of a key; a shortcut written
    // as Alt+J is looked up by the key itself.
    let pressed = if MAC && modifiers.alt { event.key_without_modifiers() } else { event.logical_key.clone() };
    let key = match &pressed {
        WinitKey::Named(named) => named_key(*named)?,
        WinitKey::Character(text) => Key::Char(text.chars().next()?.to_lowercase().next()?),
        _ => return None,
    };
    let text = typed_text(event, modifiers);
    Some(KeyPress { key, modifiers, text })
}

/// Text the key types, when [`types_text`] says it does.
fn typed_text(event: &KeyEvent, modifiers: Modifiers) -> Option<String> {
    if !types_text(modifiers, MAC) {
        return None;
    }

    let text = event.text.as_ref()?;

    if text.chars().any(char::is_control) {
        return None;
    }

    Some(text.to_string())
}

fn named_key(named: NamedKey) -> Option<Key> {
    let key = match named {
        NamedKey::Enter => Key::Enter,
        NamedKey::Tab => Key::Tab,
        NamedKey::Backspace => Key::Backspace,
        NamedKey::Delete => Key::Delete,
        NamedKey::Escape => Key::Escape,
        NamedKey::Space => Key::Space,
        NamedKey::ArrowLeft => Key::Left,
        NamedKey::ArrowRight => Key::Right,
        NamedKey::ArrowUp => Key::Up,
        NamedKey::ArrowDown => Key::Down,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        NamedKey::Insert => Key::Insert,
        NamedKey::F1 => Key::F(1),
        NamedKey::F2 => Key::F(2),
        NamedKey::F3 => Key::F(3),
        NamedKey::F4 => Key::F(4),
        NamedKey::F5 => Key::F(5),
        NamedKey::F6 => Key::F(6),
        NamedKey::F7 => Key::F(7),
        NamedKey::F8 => Key::F(8),
        NamedKey::F9 => Key::F(9),
        NamedKey::F10 => Key::F(10),
        NamedKey::F11 => Key::F(11),
        NamedKey::F12 => Key::F(12),
        _ => return None,
    };
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMAND: Modifiers = Modifiers { ctrl: false, shift: false, alt: false, meta: true };

    #[test]
    fn command_is_the_shortcut_key_on_a_mac_only() {
        assert_eq!(neutral(COMMAND, true), Modifiers::CTRL, "Cmd+C is the Ctrl+C of the keymaps");
        assert_eq!(neutral(Modifiers::CTRL, true), Modifiers::CTRL, "Control keeps working");
        assert_eq!(neutral(Modifiers { shift: true, ..COMMAND }, true), Modifiers { shift: true, ..Modifiers::CTRL });
        assert_eq!(neutral(COMMAND, false), COMMAND, "elsewhere that key is its own modifier");
    }

    #[test]
    fn a_key_types_unless_it_is_pressed_as_a_shortcut() {
        let altgr = Modifiers { alt: true, ..Modifiers::CTRL };
        assert!(types_text(Modifiers::NONE, false) && types_text(Modifiers::SHIFT, true));
        assert!(!types_text(Modifiers::CTRL, false) && !types_text(Modifiers::CTRL, true));
        assert!(!types_text(Modifiers::ALT, false), "Alt is for shortcuts on Windows and Linux");
        assert!(types_text(Modifiers::ALT, true), "Option types the third character of a key on a Mac");
        assert!(types_text(altgr, false), "AltGr");
        assert!(!types_text(altgr, true) && !types_text(COMMAND, false));
    }
}
