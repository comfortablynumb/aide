//! How AIDE looks: the colour theme and the font of the code, chosen in
//! Preferences and kept in the user's settings.

use crate::ide::Ide;
use aide_ui::{FontFile, Theme};
use aide_workspace::CodeFont;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// The themes to choose from; the last one is dark or light as the system.
pub(crate) const THEMES: [&str; 3] = ["dark", "light", SYSTEM];
const SYSTEM: &str = "system";
/// How the font that needs no choice is shown.
const DEFAULT_FONT: &str = "Default";

/// The installed fonts whose characters are all of one width. Looking
/// for them reads every font file, so that happens once, and only when
/// somebody wants to choose.
#[derive(Default)]
pub struct FontCatalog {
    found: Option<Vec<FontFile>>,
    inbox: Option<Receiver<Vec<FontFile>>>,
}

impl FontCatalog {
    fn file_of(&self, family: &str) -> Option<&FontFile> {
        self.found.iter().flatten().find(|font| font.family.eq_ignore_ascii_case(family))
    }
}

impl Ide {
    /// Name of the chosen theme; one that does not exist means dark.
    pub(crate) fn theme_name(&self) -> &'static str {
        let chosen = self.settings.user.theme.as_deref();
        THEMES.into_iter().find(|name| Some(*name) == chosen).unwrap_or(THEMES[0])
    }

    /// Whether the title bar is light; `None` when that follows the system.
    pub(crate) fn title_bar_light(&self) -> Option<bool> {
        (self.theme_name() != SYSTEM).then(|| self.theme.is_light())
    }

    /// Takes note of the colours of the system, and follows them when that
    /// is what was chosen.
    pub(crate) fn system_theme(&mut self, light: bool) {
        self.os.light = light;
        self.apply_theme();
    }

    fn apply_theme(&mut self) {
        let name = match self.theme_name() {
            SYSTEM if self.os.light => "light",
            SYSTEM => "dark",
            name => name,
        };
        self.theme = Theme::named(name);
        self.request_redraw();
    }

    pub(crate) fn font_label(&self) -> String {
        self.settings.user.code_font.family.clone().unwrap_or_else(|| DEFAULT_FONT.to_string())
    }

    /// Takes over the theme and the font of the user settings.
    pub(crate) fn apply_appearance(&mut self) {
        self.apply_font();
        self.apply_theme();
    }

    fn apply_font(&mut self) {
        let CodeFont { family, file } = self.settings.user.code_font.clone();
        let Some(family) = family else {
            self.measurer.set_code_font(None);
            return;
        };
        let stored = file.map(|file| FontFile { family: family.clone(), file });
        let found = self.os.fonts.file_of(&family).cloned();

        if stored.into_iter().chain(found).any(|font| self.measurer.set_code_font(Some(&font))) {
            return;
        }

        // Named by hand, or no longer where it was: look for it.
        self.measurer.set_code_font(None);

        match &self.os.fonts.found {
            Some(_) => self.set_status(format!("The font {family} is not installed; the default one is used")),
            None => self.look_for_fonts(),
        }
    }

    /// Starts looking for the installed fonts, unless they are known.
    pub(crate) fn look_for_fonts(&mut self) {
        if self.os.fonts.found.is_some() || self.os.fonts.inbox.is_some() {
            return;
        }

        let (outbox, inbox) = channel();
        let (system, waker) = (self.services.system.clone(), self.waker.clone());
        self.os.fonts.inbox = Some(inbox);
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(system.code_fonts());
            waker();
        }));
    }

    /// Takes the list of fonts when it is there.
    pub(crate) fn drain_fonts(&mut self) {
        let Some(inbox) = &self.os.fonts.inbox else {
            return;
        };

        match inbox.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(found) => self.os.fonts.found = Some(found),
            Err(TryRecvError::Disconnected) => self.os.fonts.found = Some(Vec::new()),
        }

        self.os.fonts.inbox = None;

        // The one of the settings may have waited for the list.
        if self.settings.user.code_font.family.is_some() {
            self.apply_font();
        }

        self.request_redraw();
    }

    pub fn set_theme(&mut self, name: &str) -> Result<(), String> {
        if !THEMES.contains(&name) {
            return Err(format!("unknown theme `{name}`; choose one of {}", THEMES.join(", ")));
        }

        self.settings.user.theme = Some(name.to_string());
        self.apply_appearance();
        self.set_status(format!("Theme: {name}"));
        self.save_user_settings()
    }

    /// The next theme of the list, or the one before.
    pub(crate) fn step_theme(&mut self, forward: bool) -> Result<(), String> {
        self.set_theme(crate::prefs::cycle(&THEMES, self.theme_name(), forward))
    }

    /// Families that can be chosen, once they were looked for.
    pub fn font_families(&self) -> Option<Vec<&str>> {
        self.os.fonts.found.as_ref().map(|found| found.iter().map(|font| font.family.as_str()).collect())
    }

    /// Draws the code in an installed font, or in the default one.
    pub fn set_font(&mut self, family: Option<&str>) -> Result<(), String> {
        let font = match family.filter(|family| !family.eq_ignore_ascii_case(DEFAULT_FONT)) {
            Some(family) => Some(self.os.fonts.file_of(family).cloned().ok_or_else(|| format!("no font named {family} with characters of one width"))?),
            None => None,
        };

        if !self.measurer.set_code_font(font.as_ref()) {
            return Err("the font cannot be read".to_string());
        }

        self.settings.user.code_font = font.map(|font| CodeFont { family: Some(font.family), file: Some(font.file) }).unwrap_or_default();
        self.set_status(format!("Code font: {}", self.font_label()));
        self.request_redraw();
        self.save_user_settings()
    }

    /// The next font of the list, or the one before; the default is first.
    pub(crate) fn step_font(&mut self, forward: bool) -> Result<(), String> {
        let Some(families) = self.font_families() else {
            self.look_for_fonts();
            return Err("Looking for the installed fonts\u{2026}".to_string());
        };
        let names: Vec<&str> = std::iter::once(DEFAULT_FONT).chain(families).collect();
        let next = crate::prefs::cycle(&names, self.font_label().as_str(), forward).to_string();
        self.set_font(Some(&next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Pref;
    use crate::services::{test_services, TestSystem};
    use aide_ui::{Font, TextMeasurer};
    use aide_workspace::MemoryFs;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    /// Knows one font file and remembers what it was asked to draw in.
    #[derive(Default)]
    struct Fonts(RefCell<Option<String>>);

    impl TextMeasurer for Fonts {
        fn mono_advance(&self, size: f32) -> f32 {
            size
        }

        fn text_width(&self, text: &str, _: Font, size: f32) -> f32 {
            text.len() as f32 * size
        }

        fn set_code_font(&self, font: Option<&FontFile>) -> bool {
            *self.0.borrow_mut() = font.map(|font| font.family.clone());
            font.is_none_or(|font| font.file == "/fonts/hack.ttf")
        }
    }

    fn ide(settings: &str) -> (Ide, Rc<Fonts>) {
        let mut services = test_services(MemoryFs::new().with_file("/w/a.rs", "").with_file("/user/settings.toml", settings));
        let hack = FontFile { family: "Hack".into(), file: "/fonts/hack.ttf".into() };
        services.system = Arc::new(TestSystem { fonts: vec![hack], ..Default::default() });
        let (mut ide, fonts) = (Ide::new(services), Rc::new(Fonts::default()));
        ide.measurer = fonts.clone();
        ide.open_folder("/w").unwrap();
        (ide, fonts)
    }

    #[test]
    fn the_theme_is_kept_and_used_at_the_next_start() {
        let (mut ide, _) = ide("");
        assert!(!ide.theme.is_light());
        ide.change_pref(Pref::Theme, true).unwrap();
        assert!(ide.theme.is_light() && ide.set_theme("pink").is_err());
        let saved = ide.services.fs.read_to_string("/user/settings.toml").unwrap();
        assert!(saved.contains("theme = \"light\""), "{saved}");
        assert!(self::ide(&saved).0.theme.is_light());
    }

    #[test]
    fn the_theme_follows_the_system_when_that_is_chosen() {
        let (mut ide, _) = ide("theme = \"system\"\n");
        assert!(!ide.theme.is_light() && ide.title_bar_light().is_none());
        ide.system_theme(true);
        assert!(ide.theme.is_light());
        ide.set_theme("dark").unwrap();
        ide.system_theme(true);
        assert_eq!((ide.theme.is_light(), ide.title_bar_light()), (false, Some(false)), "a theme that was chosen stays");
        ide.set_theme("system").unwrap();
        assert!(ide.theme.is_light());
    }

    #[test]
    fn fonts_are_looked_for_when_one_is_chosen() {
        let (mut ide, fonts) = ide("");
        assert!(ide.font_families().is_none() && ide.change_pref(Pref::CodeFont, true).is_err());
        ide.drain_fonts();
        ide.change_pref(Pref::CodeFont, true).unwrap();
        assert_eq!((ide.pref_value(Pref::CodeFont).as_str(), fonts.0.borrow().as_deref()), ("Hack", Some("Hack")));
        let saved = ide.services.fs.read_to_string("/user/settings.toml").unwrap();
        let (again, fonts) = self::ide(&saved);
        assert_eq!((fonts.0.borrow().as_deref(), again.font_families()), (Some("Hack"), None), "its file is known: nothing to look for");
        ide.change_pref(Pref::CodeFont, true).unwrap();
        assert_eq!((ide.pref_value(Pref::CodeFont).as_str(), ide.settings.user.code_font.clone()), ("Default", CodeFont::default()));
        assert!(ide.set_font(Some("Comic")).is_err());
    }

    #[test]
    fn a_font_named_by_hand_or_moved_is_found() {
        for settings in ["[code_font]\nfamily = \"hack\"\n", "[code_font]\nfamily = \"hack\"\nfile = \"/old/hack.ttf\"\n"] {
            let (mut ide, fonts) = ide(settings);
            ide.drain_fonts();
            assert_eq!(fonts.0.borrow().as_deref(), Some("Hack"));
        }

        let (mut ide, fonts) = ide("[code_font]\nfamily = \"Gone\"\n");
        ide.drain_fonts();
        assert!(fonts.0.borrow().is_none() && ide.status.contains("Gone is not installed"));
    }
}
