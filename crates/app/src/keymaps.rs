use aide_ui::Keymap;

const DEFAULT: &str = include_str!("keymaps/default.toml");
const VSCODE: &str = include_str!("keymaps/vscode.toml");
const EMACS: &str = include_str!("keymaps/emacs.toml");
const COMMON: &str = include_str!("keymaps/common.toml");

pub const PRESETS: &[&str] = &["default", "vscode", "emacs"];

/// Loads a built-in keymap preset layered over the common navigation keys.
/// Unknown names fall back to the default preset.
pub fn load(name: &str) -> Keymap {
    let preset = match name {
        "vscode" => VSCODE,
        "emacs" => EMACS,
        _ => DEFAULT,
    };
    let mut keymap = Keymap::from_toml(COMMON).expect("built-in common keymap is valid");
    keymap.extend(Keymap::from_toml(preset).expect("built-in keymap preset is valid"));
    keymap
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_ui::{Resolution, Stroke};

    fn resolve(keymap: &Keymap, keys: &str, context: &str) -> Resolution {
        let strokes: Vec<Stroke> = keys.split_whitespace().map(|key| Stroke::parse(key).unwrap()).collect();
        keymap.resolve(&strokes, &[context])
    }

    #[test]
    fn every_preset_parses_and_binds_to_registered_commands() {
        let registry = crate::commands::build_registry();

        for preset in PRESETS {
            for (keys, command, _) in load(preset).list() {
                assert!(registry.get(&command).is_some(), "{preset}: `{keys}` is bound to unknown command `{command}`");
            }
        }
    }

    #[test]
    fn default_preset_has_signature_shortcuts() {
        let keymap = load("default");
        assert_eq!(keymap.resolve(&[Stroke::DoubleShift], &["editor"]), Resolution::Command("search.everywhere".into()));
        assert_eq!(resolve(&keymap, "ctrl+d", "editor"), Resolution::Command("editor.duplicate_line".into()));
        assert_eq!(resolve(&keymap, "ctrl+y", "editor"), Resolution::Command("editor.delete_line".into()));
    }

    #[test]
    fn presets_differ_where_the_editors_differ() {
        assert_eq!(resolve(&load("vscode"), "ctrl+d", "editor"), Resolution::Command("editor.add_next_occurrence".into()));
        assert_eq!(resolve(&load("emacs"), "ctrl+x", "editor"), Resolution::Pending);
        assert_eq!(resolve(&load("emacs"), "ctrl+x ctrl+s", "editor"), Resolution::Command("file.save".into()));
    }

    #[test]
    fn presets_win_over_the_shared_keys() {
        assert_eq!(resolve(&load("default"), "ctrl+n", "editor"), Resolution::Command("file.new".into()));
        assert_eq!(resolve(&load("emacs"), "ctrl+n", "editor"), Resolution::Command("editor.down".into()));
        assert_eq!(resolve(&load("default"), "shift+f10", "editor"), Resolution::Command("run.run".into()));
        assert_eq!(resolve(&load("vscode"), "ctrl+shift+m", "editor"), Resolution::Command("window.toggle_problems".into()));
    }

    #[test]
    fn every_preset_can_copy_paste_and_replace() {
        for preset in PRESETS {
            let commands: Vec<String> = load(preset).list().into_iter().map(|(_, command, _)| command).collect();

            for needed in ["editor.copy", "editor.cut", "editor.paste", "editor.undo", "editor.select_all", "search.replace", "nav.back", "panel.copy"] {
                assert!(commands.iter().any(|command| command == needed), "{preset} has no key for {needed}");
            }
        }
    }
}
