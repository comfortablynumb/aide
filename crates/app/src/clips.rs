//! What was copied last, to paste one of the earlier texts. Kept in
//! memory only, and only so much of it.

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem};
use crate::services::{Clipboard, Services};
use std::collections::VecDeque;

/// Texts kept, how long one may be, and all of them together.
const MOST: usize = 30;
const LONGEST: usize = 256 * 1024;
const LONGEST_ALL: usize = 1024 * 1024;
/// Letters of a text shown in the list.
const SHOWN: usize = 90;

/// A clipboard that remembers what went through it, the newest first.
pub struct Remembering {
    inner: Box<dyn Clipboard>,
    texts: VecDeque<String>,
}

/// The services with a clipboard that remembers.
pub(crate) fn remembering(mut services: Services) -> Services {
    services.clipboard = Box::new(Remembering::new(services.clipboard));
    services
}

impl Remembering {
    pub fn new(inner: Box<dyn Clipboard>) -> Self {
        Self { inner, texts: VecDeque::new() }
    }

    fn keep(&mut self, text: &str) {
        if text.trim().is_empty() || text.len() > LONGEST || self.texts.front().is_some_and(|newest| newest == text) {
            return;
        }

        self.texts.retain(|known| known != text);
        self.texts.push_front(text.to_string());
        self.texts.truncate(MOST);

        while self.texts.iter().map(String::len).sum::<usize>() > LONGEST_ALL {
            self.texts.pop_back();
        }
    }
}

impl Clipboard for Remembering {
    /// What other programs copied is remembered once it is seen.
    fn get(&mut self) -> Option<String> {
        let text = self.inner.get()?;
        self.keep(&text);
        Some(text)
    }

    fn set(&mut self, text: &str) {
        self.keep(text);
        self.inner.set(text);
    }

    fn files(&mut self) -> Vec<String> {
        self.inner.files()
    }

    fn set_files(&mut self, paths: &[String]) {
        self.inner.set_files(paths);
    }

    fn recent(&self) -> Vec<&str> {
        self.texts.iter().map(String::as_str).collect()
    }

    fn forget(&mut self) {
        self.texts.clear();
    }
}

/// The first line that says something, and how much more there is.
fn item(index: usize, text: &str) -> PopupItem {
    let lines = text.lines().count();
    let first = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let detail = if lines > 1 { crate::util::count_of(lines, "line", "s") } else { String::new() };
    PopupItem { label: crate::util::truncate(first, SHOWN).replace('\t', " "), detail, action: PopupAction::Clip(index) }
}

impl Ide {
    /// Opens the list of what was copied last.
    pub fn show_clips(&mut self) -> Result<(), String> {
        self.services.clipboard.get();

        if self.services.clipboard.recent().is_empty() {
            return Err("nothing was copied yet".to_string());
        }

        crate::commands::open_popup(self, crate::popup::PopupMode::Clips);
        Ok(())
    }

    /// The texts that contain what was typed.
    pub(crate) fn clip_items(&self, query: &str) -> Vec<PopupItem> {
        let wanted = query.to_lowercase();
        let recent = self.services.clipboard.recent();
        recent
            .iter()
            .enumerate()
            .filter(|(_, text)| wanted.is_empty() || text.to_lowercase().contains(&wanted))
            .map(|(index, text)| item(index, text))
            .collect()
    }

    /// Puts one of the texts on the clipboard and pastes it.
    pub fn paste_clip(&mut self, index: usize) -> Result<(), String> {
        let text = self.services.clipboard.recent().get(index).map(|text| text.to_string()).ok_or("there is no such text")?;
        self.services.clipboard.set(&text);

        if self.editors.active_document().is_none() || self.editors_covered() {
            self.set_status("It is on the clipboard now");
            return Ok(());
        }

        self.focus = crate::ide::Focus::Editor;
        self.run_command("editor.paste", serde_json::Value::Null).map(|_| ()).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, MemoryClipboard};
    use aide_workspace::MemoryFs;

    #[test]
    fn the_newest_stand_first_and_there_is_an_end_to_them() {
        let mut clipboard = Remembering::new(Box::new(MemoryClipboard::default()));
        ["one", "two", "  ", "one"].iter().for_each(|text| clipboard.set(text));
        assert_eq!(clipboard.recent(), ["one", "two"]);
        clipboard.set(&"x".repeat(LONGEST + 1));
        assert_eq!((clipboard.recent().len(), clipboard.get().map(|text| text.len())), (2, Some(LONGEST + 1)), "copied, but not kept");
        (0..MOST + 5).for_each(|index| clipboard.set(&format!("text {index}")));
        assert_eq!(clipboard.recent().len(), MOST);
        (0..6).for_each(|index| clipboard.set(&format!("{index}{}", "y".repeat(LONGEST - 1))));
        assert_eq!(clipboard.recent().len(), 4, "no more than a megabyte");
        clipboard.forget();
        assert!(clipboard.recent().is_empty());
    }

    #[test]
    fn an_earlier_text_is_pasted_at_the_caret() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "end\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        assert!(ide.show_clips().is_err());
        ide.services.clipboard.set("\n  first\nmore\n");
        ide.services.clipboard.set("second");
        ide.show_clips().unwrap();
        let shown: Vec<(String, String)> = ide.popup.as_ref().unwrap().items.iter().map(|item| (item.label.clone(), item.detail.clone())).collect();
        assert_eq!(shown, [("second".to_string(), String::new()), ("first".to_string(), "3 lines".to_string())]);
        assert_eq!(ide.clip_items("MORE").len(), 1, "all of a text is searched");
        ide.popup.as_mut().unwrap().selected = 1;
        ide.choose_popup_item();
        assert_eq!(ide.editors.active_document().unwrap().rope().to_string(), "\n  first\nmore\nend\n");
        assert_eq!(ide.services.clipboard.recent()[0], "\n  first\nmore\n");
    }
}
