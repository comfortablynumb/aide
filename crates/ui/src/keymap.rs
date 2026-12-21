use crate::input::{Key, Modifiers};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum KeymapError {
    #[error("unknown key `{0}`")]
    UnknownKey(String),
    #[error("invalid keymap: {0}")]
    Invalid(String),
}

/// One step of a shortcut: a key with modifiers, or the Shift Shift gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stroke {
    Key { key: Key, modifiers: Modifiers },
    DoubleShift,
}

impl Stroke {
    /// Parses `ctrl+shift+f10`, `alt+enter`, `ctrl+/` or `shift shift`.
    pub fn parse(text: &str) -> Result<Self, KeymapError> {
        let lowered = text.trim().to_lowercase();

        if lowered == "shift shift" {
            return Ok(Stroke::DoubleShift);
        }

        let mut modifiers = Modifiers::NONE;
        let mut parts: Vec<&str> = lowered.split('+').collect();
        let last = if lowered.ends_with('+') { "+" } else { parts.pop().unwrap_or("") };

        for part in parts.iter().filter(|part| !part.is_empty()) {
            match *part {
                "ctrl" | "control" => modifiers.ctrl = true,
                "shift" => modifiers.shift = true,
                "alt" | "option" => modifiers.alt = true,
                "meta" | "cmd" | "win" | "super" => modifiers.meta = true,
                other => return Err(KeymapError::UnknownKey(other.to_string())),
            }
        }

        Ok(Stroke::Key { key: parse_key(last)?, modifiers })
    }

    /// The stroke as shown to people, e.g. `Ctrl+Shift+F10`; lower-cased
    /// it parses back.
    pub fn describe(&self) -> String {
        describe_stroke(self)
    }
}

fn parse_key(name: &str) -> Result<Key, KeymapError> {
    let named = match name {
        "enter" | "return" => Some(Key::Enter),
        "tab" => Some(Key::Tab),
        "backspace" => Some(Key::Backspace),
        "delete" | "del" => Some(Key::Delete),
        "escape" | "esc" => Some(Key::Escape),
        "space" => Some(Key::Space),
        "left" => Some(Key::Left),
        "right" => Some(Key::Right),
        "up" => Some(Key::Up),
        "down" => Some(Key::Down),
        "home" => Some(Key::Home),
        "end" => Some(Key::End),
        "pageup" => Some(Key::PageUp),
        "pagedown" => Some(Key::PageDown),
        "insert" => Some(Key::Insert),
        _ => None,
    };

    if let Some(key) = named {
        return Ok(key);
    }

    if let Some(number) = name.strip_prefix('f').and_then(|digits| digits.parse::<u8>().ok()) {
        return Ok(Key::F(number));
    }

    let mut chars = name.chars();

    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(Key::Char(c)),
        _ => Err(KeymapError::UnknownKey(name.to_string())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Binding {
    strokes: Vec<Stroke>,
    command: String,
    when: Option<String>,
}

#[derive(Deserialize)]
struct KeymapFile {
    #[serde(default)]
    bindings: Vec<BindingFile>,
}

#[derive(Deserialize)]
struct BindingFile {
    keys: String,
    command: String,
    #[serde(default)]
    when: Option<String>,
}

/// What a sequence of strokes means under the current contexts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Command(String),
    /// The strokes are a prefix of a longer shortcut (e.g. `ctrl+x`).
    Pending,
    Unbound,
}

/// Shortcut table. Later bindings override earlier ones; a binding with a
/// `when` context beats a global one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Keymap {
    /// Loads `bindings = [{ keys = "ctrl+s", command = "file.save" }]`.
    /// Multi-stroke shortcuts separate strokes with a space: `ctrl+x ctrl+s`.
    pub fn from_toml(source: &str) -> Result<Self, KeymapError> {
        let file: KeymapFile = toml::from_str(source).map_err(|error| KeymapError::Invalid(error.to_string()))?;
        let mut keymap = Keymap::default();

        for binding in file.bindings {
            keymap.bind(&binding.keys, &binding.command, binding.when.as_deref())?;
        }

        Ok(keymap)
    }

    pub fn bind(&mut self, keys: &str, command: &str, when: Option<&str>) -> Result<(), KeymapError> {
        let strokes = parse_sequence(keys)?;
        self.bindings.push(Binding { strokes, command: command.to_string(), when: when.map(str::to_string) });
        Ok(())
    }

    /// Removes every binding of `command`.
    pub fn unbind(&mut self, command: &str) {
        self.bindings.retain(|binding| binding.command != command);
    }

    /// Gives `command` the shortcut `keys` in place of the ones it has; an
    /// empty `keys` leaves it without. It keeps the context it was bound
    /// in, and other commands lose the same keys where the two would
    /// clash. Returns the commands that lost them.
    pub fn rebind(&mut self, command: &str, keys: &str) -> Result<Vec<String>, KeymapError> {
        let strokes = if keys.trim().is_empty() { None } else { Some(parse_sequence(keys)?) };
        let when = self.bindings.iter().find(|binding| binding.command == command).and_then(|binding| binding.when.clone());
        self.unbind(command);
        let Some(strokes) = strokes else {
            return Ok(Vec::new());
        };
        let clashes = |binding: &Binding| binding.strokes == strokes && (binding.when.is_none() || when.is_none() || binding.when == when);
        let displaced = self.bindings.iter().filter(|binding| clashes(binding)).map(|binding| binding.command.clone()).collect();
        self.bindings.retain(|binding| !clashes(binding));
        self.bindings.push(Binding { strokes, command: command.to_string(), when });
        Ok(displaced)
    }

    /// Layers `other` on top of this keymap.
    pub fn extend(&mut self, other: Keymap) {
        self.bindings.extend(other.bindings);
    }

    /// A longer shortcut bound after (or more specifically than) an exact
    /// match wins, so a preset can turn `ctrl+x` into a prefix key.
    pub fn resolve(&self, strokes: &[Stroke], contexts: &[&str]) -> Resolution {
        let active = |binding: &Binding| binding.when.as_deref().is_none_or(|when| contexts.contains(&when));
        let rank = |(index, binding): (usize, &Binding)| (binding.when.is_some(), index);
        let candidates = || self.bindings.iter().enumerate().filter(|(_, binding)| active(binding));
        let exact = candidates().filter(|(_, binding)| binding.strokes == strokes).max_by_key(|entry| rank(*entry));
        let prefix =
            candidates().filter(|(_, binding)| binding.strokes.len() > strokes.len() && binding.strokes.starts_with(strokes)).max_by_key(|entry| rank(*entry));

        match (exact, prefix) {
            (Some(exact), Some(prefix)) if rank(prefix) > rank(exact) => Resolution::Pending,
            (Some((_, binding)), _) => Resolution::Command(binding.command.clone()),
            (None, Some(_)) => Resolution::Pending,
            (None, None) => Resolution::Unbound,
        }
    }

    /// Shortcut text for a command, for menus and tooltips.
    pub fn keys_for(&self, command: &str) -> Option<String> {
        self.bindings.iter().rev().find(|binding| binding.command == command).map(|binding| describe(&binding.strokes))
    }

    /// `(keys, command, when)` for every binding, for the keymap tools.
    pub fn list(&self) -> Vec<(String, String, Option<String>)> {
        self.bindings.iter().map(|binding| (describe(&binding.strokes), binding.command.clone(), binding.when.clone())).collect()
    }
}

fn parse_sequence(keys: &str) -> Result<Vec<Stroke>, KeymapError> {
    if keys.trim().eq_ignore_ascii_case("shift shift") {
        return Ok(vec![Stroke::DoubleShift]);
    }

    keys.split_whitespace().map(Stroke::parse).collect()
}

fn describe(strokes: &[Stroke]) -> String {
    strokes.iter().map(describe_stroke).collect::<Vec<_>>().join(" ")
}

/// A shortcut text as a Mac names its keys: Command stands for the Ctrl
/// of the keymaps there, and Alt is Option. Keymap files and tools keep
/// the one spelling with Ctrl and Alt on every system.
pub fn mac_keys(keys: &str) -> String {
    keys.replace("Ctrl+", "Cmd+").replace("Alt+", "Option+")
}

fn describe_stroke(stroke: &Stroke) -> String {
    let Stroke::Key { key, modifiers } = stroke else {
        return "Shift Shift".to_string();
    };
    let mut text = String::new();

    for (held, name) in [(modifiers.ctrl, "Ctrl+"), (modifiers.alt, "Alt+"), (modifiers.shift, "Shift+"), (modifiers.meta, "Meta+")] {
        if held {
            text.push_str(name);
        }
    }

    match key {
        Key::Char(c) => text.extend(c.to_uppercase()),
        Key::F(number) => text.push_str(&format!("F{number}")),
        other => text.push_str(&format!("{other:?}")),
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(text: &str) -> Stroke {
        Stroke::parse(text).unwrap()
    }

    #[test]
    fn parses_strokes() {
        assert_eq!(stroke("Ctrl+Shift+F10"), Stroke::Key { key: Key::F(10), modifiers: Modifiers { ctrl: true, shift: true, ..Modifiers::NONE } });
        assert_eq!(stroke("alt+enter"), Stroke::Key { key: Key::Enter, modifiers: Modifiers::ALT });
        assert_eq!(stroke("ctrl+/"), Stroke::Key { key: Key::Char('/'), modifiers: Modifiers::CTRL });
        assert_eq!(stroke("ctrl++"), Stroke::Key { key: Key::Char('+'), modifiers: Modifiers::CTRL });
        assert_eq!(stroke("shift shift"), Stroke::DoubleShift);
        assert!(Stroke::parse("hyper+x").is_err());
    }

    #[test]
    fn context_bindings_beat_global_ones() {
        let mut keymap = Keymap::default();
        keymap.bind("escape", "window.focus_editor", None).unwrap();
        keymap.bind("escape", "popup.close", Some("popup")).unwrap();
        keymap.bind("ctrl+d", "old", None).unwrap();
        keymap.bind("ctrl+d", "new", None).unwrap();
        assert_eq!(keymap.resolve(&[stroke("escape")], &["editor"]), Resolution::Command("window.focus_editor".into()));
        assert_eq!(keymap.resolve(&[stroke("escape")], &["popup"]), Resolution::Command("popup.close".into()));
        assert_eq!(keymap.resolve(&[stroke("ctrl+d")], &[]), Resolution::Command("new".into()));
    }

    #[test]
    fn rebinding_keeps_the_context_and_displaces_clashing_commands() {
        let mut keymap = Keymap::default();
        keymap.bind("ctrl+d", "editor.duplicate", Some("editor")).unwrap();
        keymap.bind("ctrl+d", "tree.delete", Some("tree")).unwrap();
        keymap.bind("f9", "build", None).unwrap();
        keymap.bind("up", "tree.up", Some("tree")).unwrap();
        assert_eq!(keymap.rebind("build", "Ctrl+D").unwrap(), ["editor.duplicate", "tree.delete"]);
        assert_eq!(keymap.resolve(&[stroke("ctrl+d")], &["editor"]), Resolution::Command("build".into()));
        assert_eq!(keymap.resolve(&[stroke("f9")], &[]), Resolution::Unbound);
        assert!(keymap.rebind("tree.up", "ctrl+d").unwrap().contains(&"build".to_string()));
        assert_eq!(keymap.resolve(&[stroke("ctrl+d")], &["editor"]), Resolution::Unbound, "tree.up stays a tree shortcut");
        assert_eq!(keymap.resolve(&[stroke("ctrl+d")], &["tree"]), Resolution::Command("tree.up".into()));
        assert!(keymap.rebind("tree.up", "").unwrap().is_empty() && keymap.keys_for("tree.up").is_none());
        assert!(keymap.rebind("build", "hyper+x").is_err());
        assert_eq!(stroke(&stroke("ctrl+shift+pageup").describe().to_lowercase()), stroke("ctrl+shift+pageup"));
    }

    #[test]
    fn multi_stroke_sequences_report_pending() {
        let keymap = Keymap::from_toml("bindings = [{ keys = \"ctrl+x ctrl+s\", command = \"file.save\" }]").unwrap();
        assert_eq!(keymap.resolve(&[stroke("ctrl+x")], &[]), Resolution::Pending);
        assert_eq!(keymap.resolve(&[stroke("ctrl+x"), stroke("ctrl+s")], &[]), Resolution::Command("file.save".into()));
        assert_eq!(keymap.resolve(&[stroke("ctrl+y")], &[]), Resolution::Unbound);
        assert_eq!(keymap.keys_for("file.save").unwrap(), "Ctrl+X Ctrl+S");
    }

    #[test]
    fn a_mac_names_the_keys_its_own_way() {
        assert_eq!(mac_keys("Ctrl+Alt+B"), "Cmd+Option+B");
        assert_eq!(mac_keys("Shift+F10"), "Shift+F10");
        assert_eq!(mac_keys("Shift Shift"), "Shift Shift");
    }
}
