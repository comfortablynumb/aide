//! The user's own shortcuts: kept in `<user dir>/keymap.toml`, applied on
//! top of the chosen preset, and edited in Preferences ▸ Keymap.

use crate::ide::Ide;
use aide_ui::{Key, KeyPress, Keymap, Stroke};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const FILE: &str = "keymap.toml";
const HEADER: &str = "# Your shortcuts, applied on top of the keymap preset chosen in Preferences.\n# \"command\" = \"keys\"; an empty text leaves the command without a shortcut.\n";
/// Rows of the shortcut list visible at once.
pub const VISIBLE: usize = 9;

#[derive(Default, Serialize, Deserialize)]
struct ShortcutFile {
    #[serde(default)]
    shortcuts: BTreeMap<String, String>,
}

/// The shortcut list of the Preferences dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShortcutList {
    pub filter: String,
    /// The row the keyboard is on; `None` while it is on the preset above.
    pub selected: Option<usize>,
    pub scroll: usize,
    /// The next key press becomes the shortcut of the selected row.
    pub capturing: bool,
}

impl ShortcutList {
    /// Selects `row` of `len` and scrolls it into view.
    fn select(&mut self, row: isize, len: usize) {
        let row = row.clamp(0, len.saturating_sub(1) as isize) as usize;
        self.selected = Some(row);
        self.scroll = self.scroll.clamp((row + 1).saturating_sub(VISIBLE), row);
    }
}

/// A command and its shortcut, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutRow {
    pub command: String,
    pub title: String,
    pub keys: String,
    /// Set by the user rather than by the preset.
    pub custom: bool,
}

/// A press that may become a shortcut: it needs Ctrl, Alt or Meta, or is
/// a function key, so that typing stays possible.
fn shortcut_of(press: &KeyPress) -> Option<String> {
    let modifiers = press.modifiers;
    let usable = modifiers.ctrl || modifiers.alt || modifiers.meta || matches!(press.key, Key::F(_));
    usable.then(|| Stroke::Key { key: press.key, modifiers }.describe().to_lowercase())
}

impl Ide {
    fn shortcut_file(&self) -> Option<String> {
        self.services.user_dir.as_ref().map(|dir| format!("{dir}/{FILE}"))
    }

    /// Reads the user's shortcuts; a file with mistakes is reported and
    /// ignored.
    pub(crate) fn load_shortcuts(&mut self) {
        let text = self.shortcut_file().and_then(|file| self.services.fs.read_to_string(&file).ok());

        match text.map(|text| toml::from_str::<ShortcutFile>(&text)) {
            Some(Ok(file)) => self.input.shortcuts = file.shortcuts,
            Some(Err(error)) => self.set_status(format!("{FILE}: {}", error.message())),
            None => {}
        }
    }

    fn save_shortcuts(&mut self) -> Result<(), String> {
        let (file, dir) = self.shortcut_file().zip(self.services.user_dir.clone()).ok_or("no user directory is available")?;
        let body = toml::to_string(&ShortcutFile { shortcuts: self.input.shortcuts.clone() }).map_err(|error| error.to_string())?;
        let written = self.services.fs.create_dir_all(&dir).and_then(|_| self.services.fs.write(&file, format!("{HEADER}\n{body}").as_bytes()));
        written.map_err(|error| error.to_string())
    }

    /// The chosen preset with the user's shortcuts on top.
    pub(crate) fn reload_keymap(&mut self) {
        let chosen = self.settings.project.keymap.clone().or_else(|| self.settings.user.keymap.clone());
        let mut keymap = crate::keymaps::load(chosen.as_deref().unwrap_or(crate::keymaps::PRESETS[0]));

        for (command, keys) in &self.input.shortcuts {
            // A shortcut that no longer parses is skipped, not fatal.
            let _ = keymap.rebind(command, keys);
        }

        self.keymap = keymap;
    }

    fn command_title(&self, command: &str) -> Result<String, String> {
        let tool = self.registry.get(command).ok_or_else(|| format!("there is no command `{command}`"))?;
        Ok(tool.title.clone().unwrap_or_else(|| tool.name.clone()))
    }

    /// Gives `command` the shortcut `keys` (`ctrl+alt+b`, `ctrl+k ctrl+b`;
    /// empty for none) and saves it. Commands that used those keys in the
    /// same place lose them. Returns what was done.
    pub fn set_shortcut(&mut self, command: &str, keys: &str) -> Result<String, String> {
        let title = self.command_title(command)?;
        let mut trial: Keymap = self.keymap.clone();
        let displaced = trial.rebind(command, keys).map_err(|error| error.to_string())?;
        self.input.shortcuts.insert(command.to_string(), keys.trim().to_lowercase());
        self.save_shortcuts()?;
        self.reload_keymap();
        let shown = self.keymap.keys_for(command).unwrap_or_else(|| "no shortcut".to_string());
        let taken: Vec<String> = displaced.iter().filter_map(|other| self.command_title(other).ok()).collect();
        let note = if taken.is_empty() { String::new() } else { format!(" (taken from {})", taken.join(", ")) };
        let message = format!("{title}: {shown}{note}");
        self.set_status(message.clone());
        Ok(message)
    }

    /// The shortcut of `command` as it is shown to the person: with the
    /// names a Mac gives the keys there. Tools and the keymap file keep
    /// the spelling of [`aide_ui::Keymap::keys_for`].
    pub(crate) fn shown_keys(&self, command: &str) -> Option<String> {
        let keys = self.keymap.keys_for(command)?;
        Some(if self.services.system.command_key() { aide_ui::mac_keys(&keys) } else { keys })
    }

    /// Gives `command` back the shortcut of the preset.
    pub fn reset_shortcut(&mut self, command: &str) -> Result<String, String> {
        let title = self.command_title(command)?;
        self.input.shortcuts.remove(command);
        self.save_shortcuts()?;
        self.reload_keymap();
        let message = format!("{title}: {} (preset)", self.keymap.keys_for(command).unwrap_or_else(|| "no shortcut".to_string()));
        self.set_status(message.clone());
        Ok(message)
    }

    /// Every command with its shortcut, by title; `filter` keeps those
    /// whose title, shortcut or id contains it.
    pub fn shortcut_rows(&self, filter: &str) -> Vec<ShortcutRow> {
        let needle = filter.trim().to_lowercase();
        let row = |tool: &aide_tools::ToolInfo| ShortcutRow {
            command: tool.name.clone(),
            title: tool.title.clone().unwrap_or_default(),
            keys: self.shown_keys(&tool.name).unwrap_or_default(),
            custom: self.input.shortcuts.contains_key(&tool.name),
        };
        let matches = |row: &ShortcutRow| [&row.title, &row.keys, &row.command].iter().any(|text| text.to_lowercase().contains(&needle));
        let mut rows: Vec<ShortcutRow> = self.registry.commands().map(row).filter(matches).collect();
        rows.sort_by_key(|row| row.title.to_lowercase());
        rows
    }

    /// The list, when the Keymap category of Preferences is showing.
    fn shortcut_list(&mut self) -> Option<&mut ShortcutList> {
        self.prefs.as_mut().filter(|prefs| prefs.category == 0).map(|prefs| &mut prefs.shortcuts)
    }

    /// The key press that follows Enter or a click on a row.
    fn capture_shortcut(&mut self, press: &KeyPress, command: &str) {
        let done = match (press.key, shortcut_of(press)) {
            (Key::Escape, _) => Ok(String::new()),
            (Key::Backspace, None) => self.set_shortcut(command, ""),
            (Key::Delete, None) => self.reset_shortcut(command),
            (_, Some(keys)) => self.set_shortcut(command, &keys),
            (_, None) => return self.set_status("A shortcut needs Ctrl, Alt or a function key; Escape cancels"),
        };

        if let Some(list) = self.shortcut_list() {
            list.capturing = false;
        }

        if let Err(error) = done {
            self.set_status(error);
        }
    }

    /// Keys for the shortcut list. False when the key is not for it.
    pub(crate) fn shortcut_key(&mut self, press: &KeyPress) -> bool {
        let Some(list) = self.prefs.as_ref().filter(|prefs| prefs.category == 0 && !prefs.in_tree).map(|prefs| prefs.shortcuts.clone()) else {
            return false;
        };
        let rows = self.shortcut_rows(&list.filter);

        match (list.selected, list.capturing) {
            (Some(row), true) => match rows.get(row) {
                Some(row) => self.capture_shortcut(press, &row.command.clone()),
                None => self.edit_shortcut_list(|list| list.capturing = false),
            },
            (Some(row), false) => return self.shortcut_list_key(press, (row, rows.len())),
            (None, _) if press.key == Key::Down && !rows.is_empty() => self.edit_shortcut_list(|list| list.select(0, rows.len())),
            (None, _) => return false,
        }

        true
    }

    fn edit_shortcut_list(&mut self, edit: impl FnOnce(&mut ShortcutList)) {
        if let Some(list) = self.shortcut_list() {
            edit(list);
        }
    }

    /// A key while the keyboard is on row `row` of `len`: moving, typing
    /// into the filter, or Enter to change the shortcut.
    fn shortcut_list_key(&mut self, press: &KeyPress, (row, len): (usize, usize)) -> bool {
        let typed = press.text.clone().filter(|_| !press.modifiers.ctrl && !press.modifiers.alt);
        let row = row as isize;

        match (press.key, typed) {
            (Key::Up, _) if row == 0 => self.edit_shortcut_list(|list| list.selected = None),
            (Key::Up, _) => self.edit_shortcut_list(|list| list.select(row - 1, len)),
            (Key::Down, _) => self.edit_shortcut_list(|list| list.select(row + 1, len)),
            (Key::PageUp, _) => self.edit_shortcut_list(|list| list.select(row - VISIBLE as isize, len)),
            (Key::PageDown, _) => self.edit_shortcut_list(|list| list.select(row + VISIBLE as isize, len)),
            (Key::Enter, _) => self.edit_shortcut_list(|list| list.capturing = len > 0),
            (Key::Backspace, _) => {
                self.filter_shortcuts(|filter| filter.truncate(filter.len().saturating_sub(filter.chars().next_back().map_or(0, char::len_utf8))))
            }
            (Key::Escape | Key::Tab, _) => return false,
            (_, Some(text)) => self.filter_shortcuts(|filter| filter.push_str(&text)),
            _ => {}
        }

        true
    }

    /// Changes the filter and goes back to the first match.
    fn filter_shortcuts(&mut self, edit: impl FnOnce(&mut String)) {
        self.edit_shortcut_list(|list| {
            edit(&mut list.filter);
            (list.selected, list.scroll) = (Some(0), 0);
        });
    }

    /// A click on row `row` selects it and waits for its new shortcut; a
    /// click on the filter (`None`) puts the keyboard in the list.
    pub(crate) fn click_shortcut(&mut self, row: Option<usize>) {
        let len = self.shortcut_list().map(|list| list.filter.clone()).map(|filter| self.shortcut_rows(&filter).len()).unwrap_or(0);

        if let Some(prefs) = &mut self.prefs {
            prefs.in_tree = false;
            prefs.shortcuts.select(row.unwrap_or(0) as isize, len);
            prefs.shortcuts.capturing = row.is_some() && len > 0;
        }
    }

    /// The mouse wheel over the list.
    pub(crate) fn scroll_shortcuts(&mut self, delta: isize) {
        let len = self.shortcut_list().map(|list| list.filter.clone()).map(|filter| self.shortcut_rows(&filter).len()).unwrap_or(0);
        let last = len.saturating_sub(VISIBLE) as isize;
        self.edit_shortcut_list(|list| list.scroll = (list.scroll as isize + delta).clamp(0, last) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{Modifiers, Resolution};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "fn main() {}\n")));
        ide.open_folder("/w").unwrap();
        ide
    }

    #[test]
    fn a_mac_shows_shortcuts_with_its_own_key_names_and_stores_them_as_everywhere() {
        let mut services = test_services(MemoryFs::new().with_file("/w/a.rs", "fn main() {}\n"));
        services.system = std::sync::Arc::new(crate::services::TestSystem::mac());
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        assert_eq!(ide.shown_keys("run.build").as_deref(), Some("Cmd+F9"));
        assert_eq!(ide.keymap.keys_for("run.build").as_deref(), Some("Ctrl+F9"), "tools and the keymap file keep one spelling");
        let row = ide.shortcut_rows("build p").remove(0);
        assert_eq!(row.keys, "Cmd+F9");
        ide.set_shortcut("run.build", "Ctrl+Alt+B").unwrap();
        assert_eq!(ide.shown_keys("run.build").as_deref(), Some("Cmd+Option+B"));
        assert_eq!(resolve(&ide, "ctrl+alt+b", "editor"), Resolution::Command("run.build".into()));
    }

    fn press(key: Key, modifiers: Modifiers, text: Option<&str>) -> KeyPress {
        KeyPress { key, modifiers, text: text.map(str::to_string) }
    }

    fn resolve(ide: &Ide, keys: &str, context: &str) -> Resolution {
        ide.keymap.resolve(&[Stroke::parse(keys).unwrap()], &[context])
    }

    #[test]
    fn a_shortcut_is_saved_wins_over_the_preset_and_survives_a_preset_change() {
        let mut ide = ide();
        assert_eq!(resolve(&ide, "ctrl+d", "editor"), Resolution::Command("editor.duplicate_line".into()));
        let message = ide.set_shortcut("run.build", "Ctrl+D").unwrap();
        assert_eq!(message, "Build Project: Ctrl+D (taken from Duplicate Line or Selection)");
        assert_eq!(resolve(&ide, "ctrl+d", "editor"), Resolution::Command("run.build".into()));
        assert_eq!(resolve(&ide, "ctrl+f9", "editor"), Resolution::Unbound, "the old shortcut is gone");
        let saved = ide.services.fs.read_to_string("/user/keymap.toml").unwrap();
        assert!(saved.contains("\"run.build\" = \"ctrl+d\""), "{saved}");
        ide.set_keymap("vscode").unwrap();
        assert_eq!(resolve(&ide, "ctrl+d", "editor"), Resolution::Command("run.build".into()));
        ide.input.shortcuts.clear();
        ide.load_user_settings();
        assert_eq!(ide.keymap.keys_for("run.build").as_deref(), Some("Ctrl+D"), "read back from the file");
        ide.set_shortcut("run.build", "").unwrap();
        assert_eq!(ide.keymap.keys_for("run.build"), None);
        assert!(ide.reset_shortcut("run.build").unwrap().ends_with("(preset)"));
        assert!(ide.keymap.keys_for("run.build").is_some());
        assert!(ide.set_shortcut("no.such", "ctrl+1").is_err() && ide.set_shortcut("run.build", "hyper+x").is_err());
    }

    #[test]
    fn the_list_filters_and_captures_a_new_shortcut() {
        let mut ide = ide();
        ide.open_preferences();
        ide.prefs_key(&press(Key::Tab, Modifiers::NONE, None));
        ide.prefs_key(&press(Key::Down, Modifiers::NONE, None));

        for letter in ["b", "u", "i", "l", "d", " ", "p"] {
            ide.prefs_key(&press(Key::Char(letter.chars().next().unwrap()), Modifiers::NONE, Some(letter)));
        }

        let list = ide.prefs.as_ref().unwrap().shortcuts.clone();
        let rows = ide.shortcut_rows(&list.filter);
        assert_eq!((list.filter.as_str(), list.selected, rows[0].command.as_str(), rows[0].custom), ("build p", Some(0), "run.build", false));
        ide.prefs_key(&press(Key::Enter, Modifiers::NONE, None));
        ide.prefs_key(&press(Key::Char('b'), Modifiers::NONE, Some("b")));
        assert!(ide.prefs.as_ref().unwrap().shortcuts.capturing && ide.status.contains("needs Ctrl"), "a plain letter is refused");
        ide.prefs_key(&press(Key::Char('b'), Modifiers { ctrl: true, alt: true, ..Modifiers::NONE }, None));
        let row = ide.shortcut_rows("build p").remove(0);
        assert_eq!((row.keys.as_str(), row.custom, ide.prefs.as_ref().unwrap().shortcuts.capturing), ("Ctrl+Alt+B", true, false));
        ide.click_shortcut(Some(0));
        ide.prefs_key(&press(Key::Delete, Modifiers::NONE, None));
        assert!(!ide.shortcut_rows("build p")[0].custom && ide.prefs.is_some());
        ide.click_shortcut(Some(0));
        ide.prefs_key(&press(Key::Escape, Modifiers::NONE, None));
        assert!(ide.prefs.is_some(), "Escape only cancels the capture");
        ide.scroll_shortcuts(-3);
        assert_eq!(ide.prefs.as_ref().unwrap().shortcuts.scroll, 0);
    }
}
