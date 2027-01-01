//! The Preferences dialog: a tree of categories on the left, the settings
//! of the chosen category on the right. Every change applies at once and
//! is saved in the user's `settings.toml`.

use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Key, KeyPress};
use aide_workspace::SettingsFile;

const FONT_SIZES: std::ops::RangeInclusive<i32> = 8..=40;
const FLAGS: [Option<bool>; 3] = [None, Some(true), Some(false)];

/// A node of the category tree: its label, its depth and the sections
/// shown for it. A parent shows the sections of all its children.
pub struct Category {
    pub label: &'static str,
    pub depth: usize,
    pub sections: &'static [&'static str],
}

pub const CATEGORIES: [Category; 12] = [
    Category { label: "Keymap", depth: 0, sections: &["Keymap"] },
    Category { label: "Editor", depth: 0, sections: &["General", "Code Insight", "Saving"] },
    Category { label: "General", depth: 1, sections: &["General"] },
    Category { label: "Code Insight", depth: 1, sections: &["Code Insight"] },
    Category { label: "Saving", depth: 1, sections: &["Saving"] },
    Category { label: "Tools", depth: 0, sections: &["Agent", "Debugger", "Git"] },
    Category { label: "Agent", depth: 1, sections: &["Agent"] },
    Category { label: "Debugger", depth: 1, sections: &["Debugger"] },
    Category { label: "Git", depth: 1, sections: &["Git"] },
    Category { label: "Appearance", depth: 0, sections: &["Appearance"] },
    Category { label: "Notifications", depth: 0, sections: &["Notifications"] },
    Category { label: "Updates", depth: 0, sections: &["Updates"] },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pref {
    Keymap,
    FontSize,
    LineNumbers,
    IndentGuides,
    ShowWhitespace,
    WordWrap,
    Minimap,
    StickyScroll,
    Breadcrumbs,
    PreviewTabs,
    BuildFlags,
    InlayHints,
    SemanticHighlighting,
    CodeVision,
    FormatOnSave,
    TrimTrailingWhitespace,
    InsertFinalNewline,
    AutoSave,
    CheckOnSave,
    ReviewAgentEdits,
    Exceptions,
    SideBySide,
    WatchCi,
    Theme,
    CodeFont,
    Notifications,
    CheckUpdates,
}

impl Pref {
    pub const ALL: [Pref; 27] = [
        Pref::Keymap,
        Pref::FontSize,
        Pref::LineNumbers,
        Pref::IndentGuides,
        Pref::ShowWhitespace,
        Pref::WordWrap,
        Pref::Minimap,
        Pref::StickyScroll,
        Pref::Breadcrumbs,
        Pref::PreviewTabs,
        Pref::BuildFlags,
        Pref::InlayHints,
        Pref::SemanticHighlighting,
        Pref::CodeVision,
        Pref::FormatOnSave,
        Pref::TrimTrailingWhitespace,
        Pref::InsertFinalNewline,
        Pref::AutoSave,
        Pref::CheckOnSave,
        Pref::ReviewAgentEdits,
        Pref::Exceptions,
        Pref::SideBySide,
        Pref::WatchCi,
        Pref::Theme,
        Pref::CodeFont,
        Pref::Notifications,
        Pref::CheckUpdates,
    ];

    /// Section, label and a line of help.
    pub fn describe(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Pref::Keymap => ("Keymap", "Keymap", "The shortcut preset: default, vscode or emacs"),
            Pref::FontSize => ("General", "Font size", "Size of the code font, 8 to 40"),
            Pref::LineNumbers => ("General", "Line numbers", "Show line numbers beside the code"),
            Pref::IndentGuides => ("General", "Indent guides", "Thin lines at every level of indentation"),
            Pref::ShowWhitespace => ("General", "Show white space", "Dots for spaces and arrows for tabs"),
            Pref::WordWrap => ("General", "Word wrap", "Show lines wider than the window on several rows"),
            Pref::Minimap => ("General", "Minimap", "The whole file in small beside the scroll bar; click or drag there to scroll"),
            Pref::StickyScroll => ("General", "Sticky scroll", "Keep the first lines of the functions and types in view at the top"),
            Pref::Breadcrumbs => ("General", "Breadcrumbs", "Show the path of the file and the blocks around the caret over the code"),
            Pref::PreviewTabs => ("General", "Preview tabs", "Show files clicked in the Project tree in one tab that is used again; a double click keeps it"),
            Pref::BuildFlags => (
                "Code Insight",
                "Read C and C++ build flags",
                "Run CMake, or make without building, when a C or C++ file is opened, so that clangd knows the include folders",
            ),
            Pref::InlayHints => ("Code Insight", "Inlay hints", "Parameter names and inferred types from the language server"),
            Pref::SemanticHighlighting => ("Code Insight", "Semantic highlighting", "Colour names by what the language server says they are"),
            Pref::CodeVision => ("Code Insight", "Usage counts", "Show how often a function is used after its declaration"),
            Pref::FormatOnSave => ("Saving", "Format on save", "Reformat the file when saving; by default each language decides"),
            Pref::TrimTrailingWhitespace => ("Saving", "Trim trailing spaces", "Remove spaces at line ends when saving; by default each language decides"),
            Pref::InsertFinalNewline => ("Saving", "End files with a newline", "Add a final line break when saving"),
            Pref::AutoSave => ("Saving", "Save when leaving the window", "Save changed files when you switch to another program"),
            Pref::CheckOnSave => {
                ("Saving", "Check on save", "Run the linter of the file (Clippy, go vet, Ruff, ESLint ...) and list what it finds under Problems")
            }
            Pref::ReviewAgentEdits => ("Agent", "Review agent edits", "Show an agent's file changes as diffs to accept or reject"),
            Pref::Exceptions => ("Debugger", "Stop at panics and exceptions", "Uncaught ones, all of them (also those the program handles), or none"),
            Pref::SideBySide => ("Git", "Side by side", "Show the two versions of a changed file beside each other"),
            Pref::WatchCi => ("Git", "Watch CI after a push", "Ask GitHub how the checks of pushed commits go, and say how they ended; needs its program, gh"),
            Pref::Theme => ("Appearance", "Theme", "Colours of the whole window: dark, light, or as the system is set"),
            Pref::CodeFont => ("Appearance", "Code font", "One of the installed fonts whose characters are all of one width"),
            Pref::Notifications => (
                "Notifications",
                "Notify in other programs",
                "Say through the system when an agent is done or needs you, and how CI went, while AIDE is not in front",
            ),
            Pref::CheckUpdates => ("Updates", "Check for updates", "Look once a day whether a newer AIDE was released; nothing is installed"),
        }
    }

    /// Settings with a third state that leaves the choice to the language.
    fn follows_language(self) -> bool {
        matches!(self, Pref::FormatOnSave | Pref::TrimTrailingWhitespace)
    }

    /// What a setting that was never touched is.
    fn starts_on(self) -> bool {
        !matches!(self, Pref::ShowWhitespace | Pref::WordWrap | Pref::PreviewTabs | Pref::AutoSave | Pref::CheckOnSave | Pref::SideBySide)
    }

    /// Drawn as a value between two arrows instead of an on/off switch.
    pub fn is_stepped(self) -> bool {
        self.follows_language() || matches!(self, Pref::Keymap | Pref::FontSize | Pref::Exceptions | Pref::Theme | Pref::CodeFont)
    }
}

/// The open dialog: the chosen category, the row the keyboard is on and
/// which of the two columns has the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub category: usize,
    pub selected: usize,
    pub in_tree: bool,
    /// The shortcut list of the Keymap category.
    pub shortcuts: crate::shortcuts::ShortcutList,
}

impl Default for Preferences {
    fn default() -> Self {
        Self { category: 0, selected: 0, in_tree: true, shortcuts: Default::default() }
    }
}

impl Preferences {
    /// The settings of the chosen category, in display order.
    pub fn shown(&self) -> Vec<Pref> {
        let sections = CATEGORIES[self.category.min(CATEGORIES.len() - 1)].sections;
        Pref::ALL.into_iter().filter(|pref| sections.contains(&pref.describe().0)).collect()
    }

    /// The setting the keyboard is on.
    pub fn current(&self) -> Option<Pref> {
        self.shown().get(self.selected).copied()
    }

    fn choose(&mut self, category: usize) {
        self.category = category.min(CATEGORIES.len() - 1);
        self.selected = 0;
    }

    /// Moves up or down in the column that has the keyboard.
    fn step(&mut self, delta: isize) {
        let moved = |at: usize, len: usize| (at as isize + delta).clamp(0, len as isize - 1) as usize;

        match self.in_tree {
            true => self.choose(moved(self.category, CATEGORIES.len())),
            false => self.selected = moved(self.selected, self.shown().len().max(1)),
        }
    }
}

/// Where an on/off preference is kept in a settings file.
fn flag_of(file: &mut SettingsFile, pref: Pref) -> Option<&mut Option<bool>> {
    Some(match pref {
        Pref::LineNumbers => &mut file.editor.line_numbers,
        Pref::IndentGuides => &mut file.editor.indent_guides,
        Pref::ShowWhitespace => &mut file.editor.show_whitespace,
        Pref::WordWrap => &mut file.editor.word_wrap,
        Pref::Minimap => &mut file.editor.minimap,
        Pref::StickyScroll => &mut file.editor.sticky_scroll,
        Pref::Breadcrumbs => &mut file.editor.breadcrumbs,
        Pref::PreviewTabs => &mut file.editor.preview_tabs,
        Pref::BuildFlags => &mut file.editor.build_flags,
        Pref::AutoSave => &mut file.editor.auto_save,
        Pref::InlayHints => &mut file.editor.inlay_hints,
        Pref::SemanticHighlighting => &mut file.editor.semantic_highlighting,
        Pref::CodeVision => &mut file.editor.code_vision,
        Pref::FormatOnSave => &mut file.editor.format_on_save,
        Pref::TrimTrailingWhitespace => &mut file.editor.trim_trailing_whitespace,
        Pref::InsertFinalNewline => &mut file.editor.insert_final_newline,
        Pref::CheckOnSave => &mut file.check.on_save,
        Pref::ReviewAgentEdits => &mut file.agent.review_edits,
        Pref::SideBySide => &mut file.git.side_by_side,
        Pref::WatchCi => &mut file.git.watch_ci,
        Pref::Notifications => &mut file.notifications.enabled,
        Pref::CheckUpdates => &mut file.updates.check,
        Pref::Keymap | Pref::FontSize | Pref::Exceptions | Pref::Theme | Pref::CodeFont => return None,
    })
}

/// The entry after (or before) `current`, wrapping around.
pub(crate) fn cycle<T: PartialEq + Copy>(items: &[T], current: T, forward: bool) -> T {
    let at = items.iter().position(|item| *item == current).unwrap_or(0) as isize;
    items[(at + if forward { 1 } else { -1 }).rem_euclid(items.len() as isize) as usize]
}

impl Ide {
    pub fn open_preferences(&mut self) {
        self.close_popup();
        self.menu = None;
        self.prefs = Some(Preferences::default());
        self.look_for_fonts();
        self.request_redraw();
    }

    /// The keymap in effect; a name no preset has means the default.
    fn keymap_name(&self) -> String {
        let presets = crate::keymaps::PRESETS;
        let chosen = self.settings.project.keymap.clone().or_else(|| self.settings.user.keymap.clone());
        chosen.filter(|name| presets.contains(&name.as_str())).unwrap_or_else(|| presets[0].to_string())
    }

    fn font_size(&self) -> f32 {
        self.settings.user.editor.font_size.unwrap_or(14.0)
    }

    /// The value as the dialog shows it.
    pub fn pref_value(&self, pref: Pref) -> String {
        let mut user = self.settings.user.clone();
        let flag = flag_of(&mut user, pref).and_then(|flag| *flag);

        match (pref, flag) {
            (Pref::Keymap, _) => self.keymap_name(),
            (Pref::FontSize, _) => format!("{}", self.font_size()),
            (Pref::Exceptions, _) => crate::util::capitalized(self.exceptions().name()),
            (Pref::Theme, _) => crate::util::capitalized(self.theme_name()),
            (Pref::CodeFont, _) => self.font_label(),
            (_, None) if pref.follows_language() => "Language default".to_string(),
            _ if flag.unwrap_or(pref.starts_on()) => "On".to_string(),
            _ => "Off".to_string(),
        }
    }

    /// Moves a preference to its next (or previous) value, applies it to
    /// the open editors and saves the user settings.
    pub fn change_pref(&mut self, pref: Pref, forward: bool) -> Result<(), String> {
        match pref {
            Pref::Keymap => {
                let current = self.keymap_name();
                return self.set_keymap(cycle(crate::keymaps::PRESETS, current.as_str(), forward));
            }
            Pref::Exceptions => return self.step_exceptions(forward),
            Pref::Theme => return self.step_theme(forward),
            Pref::CodeFont => return self.step_font(forward),
            Pref::CheckOnSave => return self.toggle_check_on_save().map(|_| ()),
            Pref::SideBySide => return self.toggle_git_sides().map(|_| ()),
            Pref::FontSize => {
                let size = self.font_size().round() as i32 + if forward { 1 } else { -1 };
                self.settings.user.editor.font_size = Some(size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end()) as f32);
            }
            Pref::CheckUpdates if !self.checks_updates() => {
                self.settings.user.updates.check = Some(true);
                self.os.updates = Default::default();
            }
            _ => {
                let follows = pref.follows_language();

                if let Some(flag) = flag_of(&mut self.settings.user, pref) {
                    *flag = if follows { cycle(&FLAGS, *flag, forward) } else { Some(!flag.unwrap_or(pref.starts_on())) };
                }
            }
        }

        self.apply_settings();
        self.save_user_settings()
    }

    /// Resolves the settings of every open file again.
    pub(crate) fn apply_settings(&mut self) {
        for index in self.editors.document_tabs() {
            let Some(path) = self.editors.document(index).and_then(|document| document.path.clone()) else {
                continue;
            };
            let settings = self.settings.resolve(&path, self.languages.config_for_path(&path));

            if let Some((document, _)) = self.editors.pair_mut(index) {
                document.set_settings(settings);
            }
        }

        self.refresh_server_views_of_open_files();
        self.request_redraw();
    }

    /// Changes the setting numbered `row` in [`Pref::ALL`] and puts the
    /// keyboard on it.
    fn step_pref(&mut self, row: usize, forward: bool) {
        let Some(pref) = Pref::ALL.get(row).copied() else {
            return;
        };

        if let Some(prefs) = &mut self.prefs {
            prefs.in_tree = false;
            prefs.shortcuts.selected = None;
            prefs.selected = prefs.shown().iter().position(|shown| *shown == pref).unwrap_or(prefs.selected);
        }

        if let Err(error) = self.change_pref(pref, forward) {
            self.set_status(error);
        }
    }

    fn step_current(&mut self, forward: bool) {
        let current = self.prefs.as_ref().and_then(Preferences::current);

        if let Some(row) = current.and_then(|pref| Pref::ALL.iter().position(|other| *other == pref)) {
            self.step_pref(row, forward);
        }
    }

    /// Keys while the dialog is open. Up/Down move in the column that has
    /// the keyboard, Tab switches column, Left/Right/Space/Enter change
    /// the setting, Escape closes. Nothing reaches the editor.
    pub(crate) fn prefs_key(&mut self, press: &KeyPress) {
        if self.shortcut_key(press) {
            return;
        }

        let Some(prefs) = &mut self.prefs else {
            return;
        };

        match (press.key, prefs.in_tree) {
            (Key::Escape, _) => self.prefs = None,
            (Key::Up, _) => prefs.step(-1),
            (Key::Down, _) => prefs.step(1),
            (Key::Tab, _) => prefs.in_tree = !prefs.in_tree,
            (Key::Right | Key::Enter, true) => prefs.in_tree = false,
            (Key::Left, false) => self.step_current(false),
            (Key::Right | Key::Space | Key::Enter, false) => self.step_current(true),
            _ => {}
        }
    }

    /// A mouse press while the dialog is open.
    pub(crate) fn click_prefs(&mut self, target: Option<Target>) {
        match target {
            Some(Target::PrefRow(row)) => self.step_pref(row, true),
            Some(Target::PrefStep { row, forward }) => self.step_pref(row, forward),
            Some(Target::ShortcutRow(row)) => self.click_shortcut(Some(row)),
            Some(Target::ShortcutFilter) => self.click_shortcut(None),
            Some(Target::PrefCategory(category)) => {
                if let Some(prefs) = &mut self.prefs {
                    prefs.choose(category);
                    prefs.in_tree = true;
                }
            }
            Some(Target::PrefArea | Target::ModalTitle(_)) => {}
            _ => self.prefs = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::Modifiers;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "fn main() {}\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    fn press(key: Key) -> KeyPress {
        KeyPress { key, modifiers: Modifiers::NONE, text: None }
    }

    #[test]
    fn changes_apply_to_open_files_and_are_saved() {
        let mut ide = ide();
        assert_eq!(ide.pref_value(Pref::InlayHints), "On");
        ide.change_pref(Pref::InlayHints, true).unwrap();
        ide.change_pref(Pref::FontSize, true).unwrap();
        let settings = &ide.editors.active_document().unwrap().settings;
        assert_eq!((settings.inlay_hints, settings.font_size), (false, 15.0));
        let saved = ide.services.fs.read_to_string("/user/settings.toml").unwrap();
        assert!(saved.contains("inlay_hints = false") && saved.contains("font_size = 15.0"), "{saved}");
        ide.settings.user.editor.font_size = Some(40.0);
        ide.change_pref(Pref::FontSize, true).unwrap();
        assert_eq!(ide.pref_value(Pref::FontSize), "40");
    }

    #[test]
    fn a_switch_nobody_touched_shows_what_is_so() {
        let untouched = ide().settings.resolve("/w/a.rs", None);

        for pref in Pref::ALL.into_iter().filter(|pref| !pref.is_stepped()) {
            let mut ide = ide();
            let shown = ide.pref_value(pref) == "On";
            *flag_of(&mut ide.settings.user, pref).unwrap() = Some(shown);
            assert_eq!(ide.settings.resolve("/w/a.rs", None), untouched, "{pref:?}");
        }

        let ide = ide();
        let others = [(Pref::CheckOnSave, ide.checks_on_save()), (Pref::SideBySide, ide.git_side_by_side()), (Pref::CheckUpdates, ide.checks_updates())];
        others.iter().for_each(|(pref, on)| assert_eq!(ide.pref_value(*pref) == "On", *on, "{pref:?}"));
    }

    #[test]
    fn the_dialog_shows_the_version() {
        let mut ide = ide();
        ide.open_preferences();
        ide.paint();
        let version = format!("AIDE {}", crate::VERSION);
        assert!(ide.scene.nodes.iter().any(|node| node.label == version));
    }

    #[test]
    fn language_settings_have_a_default_state_and_keymaps_cycle() {
        let mut ide = ide();
        assert_eq!(ide.pref_value(Pref::FormatOnSave), "Language default");
        ide.change_pref(Pref::FormatOnSave, true).unwrap();
        assert_eq!(ide.pref_value(Pref::FormatOnSave), "On");
        ide.change_pref(Pref::FormatOnSave, true).unwrap();
        ide.change_pref(Pref::FormatOnSave, true).unwrap();
        assert_eq!(ide.settings.user.editor.format_on_save, None);
        ide.change_pref(Pref::Keymap, false).unwrap();
        assert_eq!(ide.pref_value(Pref::Keymap), "emacs");
        ide.change_pref(Pref::Keymap, true).unwrap();
        assert_eq!(ide.pref_value(Pref::Keymap), "default");
        ide.settings.user.keymap = Some("a preset that no longer exists".into());
        assert_eq!(ide.pref_value(Pref::Keymap), "default");
    }

    #[test]
    fn categories_choose_what_is_shown() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.shown(), [Pref::Keymap]);
        prefs.step(1);
        assert_eq!((prefs.category, prefs.shown().len()), (1, 18), "Editor shows its three sections");
        prefs.choose(4);
        assert_eq!(prefs.shown(), [Pref::FormatOnSave, Pref::TrimTrailingWhitespace, Pref::InsertFinalNewline, Pref::AutoSave, Pref::CheckOnSave]);
        prefs.in_tree = false;
        prefs.step(5);
        assert_eq!(prefs.current(), Some(Pref::CheckOnSave));
        assert!(CATEGORIES.iter().all(|category| Pref::ALL.iter().any(|pref| category.sections.contains(&pref.describe().0))));
    }

    #[test]
    fn keys_and_clicks_drive_the_dialog() {
        let mut ide = ide();
        ide.open_preferences();
        ide.prefs_key(&press(Key::Down));
        ide.prefs_key(&press(Key::Down));
        ide.prefs_key(&press(Key::Right));
        ide.prefs_key(&press(Key::Down));
        ide.prefs_key(&press(Key::Space));
        let prefs = ide.prefs.clone().unwrap();
        assert_eq!((prefs.category, prefs.selected, prefs.in_tree, ide.pref_value(Pref::LineNumbers).as_str()), (2, 1, false, "Off"));
        ide.click_prefs(Some(Target::PrefStep { row: 1, forward: false }));
        assert_eq!((ide.prefs.as_ref().unwrap().selected, ide.pref_value(Pref::FontSize).as_str()), (0, "13"));
        ide.click_prefs(Some(Target::PrefCategory(6)));
        assert_eq!(ide.prefs.as_ref().unwrap().current(), Some(Pref::ReviewAgentEdits));
        ide.click_prefs(Some(Target::PrefArea));
        assert!(ide.prefs.is_some());
        ide.click_prefs(Some(Target::PrefBackdrop));
        assert!(ide.prefs.is_none());
        ide.open_preferences();
        ide.prefs_key(&press(Key::Escape));
        assert!(ide.prefs.is_none());
    }
}
