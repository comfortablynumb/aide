//! The options of the Find and Find in Files prompts: match case, whole
//! words, regular expression, a file mask and the folder searched.

use crate::fields::FieldId;
use crate::find::{FileSearch, Query, DEFAULT_LIMIT};
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::text_field::{FieldKey, TextField};
use aide_ui::{Key, KeyPress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchOption {
    Case,
    Words,
    Regex,
}

impl SearchOption {
    pub const ALL: [SearchOption; 3] = [SearchOption::Case, SearchOption::Words, SearchOption::Regex];

    /// The button's caption, its name and the key that toggles it with Alt.
    pub fn describe(self) -> (&'static str, &'static str, char) {
        match self {
            SearchOption::Case => ("Aa", "Match case", 'c'),
            SearchOption::Words => ("W", "Whole words", 'w'),
            SearchOption::Regex => (".*", "Regular expression", 'x'),
        }
    }
}

/// Kept between searches, so the options stay as they were left.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchForm {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Files to search, e.g. `*.rs, toml, !docs/*`; empty for all.
    pub mask: TextField,
    /// Folder to search; the whole project when `None`.
    pub scope: Option<String>,
    /// Typing goes to the file mask instead of the text to find.
    pub editing_mask: bool,
    /// What Replace puts in place of the text found, and whether typing
    /// goes there.
    pub replacement: TextField,
    pub editing_replacement: bool,
}

impl SearchForm {
    pub fn is_on(&self, option: SearchOption) -> bool {
        match option {
            SearchOption::Case => self.case_sensitive,
            SearchOption::Words => self.whole_word,
            SearchOption::Regex => self.regex,
        }
    }

    pub fn toggle(&mut self, option: SearchOption) {
        let flag = match option {
            SearchOption::Case => &mut self.case_sensitive,
            SearchOption::Words => &mut self.whole_word,
            SearchOption::Regex => &mut self.regex,
        };
        *flag = !*flag;
    }

    /// Tab: from the text to find to its replacement, the file mask and
    /// back, as far as the prompt has them.
    fn next_field(&mut self, mode: PopupMode) {
        let (replacement, mask) = (self.editing_replacement, self.editing_mask);
        self.editing_replacement = mode.replaces() && !replacement && !mask;
        self.editing_mask = mode.is_in_files() && !mask && (replacement || !mode.replaces());
    }

    /// The query for `text` with the options applied. Without match case
    /// the search ignores case unless the text has an upper-case letter.
    pub fn query(&self, text: &str) -> Query {
        Query { text: text.to_string(), regex: self.regex, case_sensitive: self.case_sensitive.then_some(true), whole_word: self.whole_word }
    }

    pub fn file_search(&self, text: &str) -> FileSearch {
        let mask = Some(self.mask.trim().to_string()).filter(|mask| !mask.is_empty());
        FileSearch { query: self.query(text), mask, scope: self.scope.clone(), limit: DEFAULT_LIMIT }
    }
}

impl PopupMode {
    /// Prompts that show the search options.
    pub fn has_search_options(self) -> bool {
        matches!(self, PopupMode::Find | PopupMode::Replace) || self.is_in_files()
    }

    /// Prompts with a file mask, which search the project.
    pub fn is_in_files(self) -> bool {
        matches!(self, PopupMode::FindInFiles | PopupMode::ReplaceInFiles)
    }

    /// Prompts with a field for what goes in place of the text found.
    pub fn replaces(self) -> bool {
        matches!(self, PopupMode::Replace | PopupMode::ReplaceInFiles)
    }
}

impl Ide {
    /// Keys of the search options while a find prompt is open: Alt+C,
    /// Alt+W and Alt+X toggle them, Tab moves between the text and the
    /// file mask. True when the key was used.
    pub(crate) fn search_form_key(&mut self, press: &KeyPress) -> bool {
        let Some(mode) = self.popup.as_ref().map(|popup| popup.mode).filter(|mode| mode.has_search_options()) else {
            return false;
        };
        let toggled = SearchOption::ALL.into_iter().find(|option| press.modifiers.alt && press.key == Key::Char(option.describe().2));

        if let Some(option) = toggled {
            self.search.toggle(option);
            self.preview_find();
            return true;
        }

        match (press.key, self.search.editing_mask) {
            (Key::Tab, _) => self.search.next_field(mode),
            (Key::Enter, _) if mode == PopupMode::Replace => self.replace_from_prompt(press.modifiers.ctrl),
            (Key::Enter | Key::Escape, _) => return false,
            (_, true) => return self.type_in(FieldId::Mask, press) != FieldKey::Ignored,
            _ if mode.replaces() && self.search.editing_replacement => return self.type_in(FieldId::Replacement, press) != FieldKey::Ignored,
            _ => return false,
        }

        true
    }

    /// Opens Find in Files for a folder, or for the whole project.
    pub(crate) fn open_find_in_files(&mut self, scope: Option<String>) {
        self.search.scope = scope;
        self.search.editing_mask = false;
        self.popup = Some(crate::popup::Popup::new(PopupMode::FindInFiles));
        self.focus = crate::ide::Focus::Popup;
        self.request_redraw();
    }

    /// What the prompt says it searches.
    pub(crate) fn search_scope_label(&self) -> String {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or_default();

        match &self.search.scope {
            Some(scope) if scope != root => format!("In {}", aide_workspace::relative_to(scope, root)),
            _ => "In the whole project".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::Modifiers;
    use aide_workspace::MemoryFs;

    fn key(key: Key, modifiers: Modifiers, text: Option<&str>) -> KeyPress {
        KeyPress { key, modifiers, text: text.map(str::to_string) }
    }

    #[test]
    fn options_shape_the_query() {
        let mut form = SearchForm::default();
        assert_eq!(form.query("a").case_sensitive, None);
        SearchOption::ALL.into_iter().for_each(|option| form.toggle(option));
        let query = form.query("a.b");
        assert!(query.regex && query.whole_word && query.case_sensitive == Some(true));
        assert!(SearchOption::ALL.into_iter().all(|option| form.is_on(option)));
        form.mask = "  ".into();
        assert_eq!(form.file_search("x").mask, None);
    }

    #[test]
    fn keys_toggle_options_and_edit_the_mask() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/src/a.rs", "x")));
        ide.open_folder("/w").unwrap();
        assert!(!ide.search_form_key(&key(Key::Tab, Modifiers::NONE, None)), "no prompt is open");
        ide.open_find_in_files(Some("/w/src".into()));
        assert_eq!(ide.search_scope_label(), "In src");
        assert!(ide.search_form_key(&key(Key::Char('x'), Modifiers::ALT, None)) && ide.search.regex);
        assert!(!ide.search_form_key(&key(Key::Char('r'), Modifiers::NONE, Some("r"))), "typing goes to the text");
        assert!(ide.search_form_key(&key(Key::Tab, Modifiers::NONE, None)) && ide.search.editing_mask);

        for c in ["r", "s", "x"] {
            ide.search_form_key(&key(Key::Char('r'), Modifiers::NONE, Some(c)));
        }

        ide.search_form_key(&key(Key::Backspace, Modifiers::NONE, None));
        assert_eq!(ide.search.mask, "rs");
        ide.open_find_in_files(None);
        assert_eq!((ide.search_scope_label().as_str(), ide.search.editing_mask), ("In the whole project", false));
    }
}
