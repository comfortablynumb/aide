use aide_ui::{Key, KeyPress, Modifiers};
use winit::event::KeyEvent;
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};

pub(crate) fn modifiers(state: ModifiersState) -> Modifiers {
    Modifiers { ctrl: state.control_key(), shift: state.shift_key(), alt: state.alt_key(), meta: state.super_key() }
}

/// Translates a winit key-down into the platform-neutral form.
pub(crate) fn key_press(event: &KeyEvent, state: ModifiersState) -> Option<KeyPress> {
    let modifiers = modifiers(state);
    let key = match &event.logical_key {
        WinitKey::Named(named) => named_key(*named)?,
        WinitKey::Character(text) => Key::Char(text.chars().next()?.to_lowercase().next()?),
        _ => return None,
    };
    let text = typed_text(event, modifiers);
    Some(KeyPress { key, modifiers, text })
}

/// Text the key types. Ctrl+Alt together is AltGr on Windows layouts, so it
/// still types; Ctrl or Alt alone is a shortcut.
fn typed_text(event: &KeyEvent, modifiers: Modifiers) -> Option<String> {
    let altgr = modifiers.ctrl && modifiers.alt;

    if (modifiers.ctrl || modifiers.alt || modifiers.meta) && !altgr {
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
