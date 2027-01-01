//! Snippets: the ones that come with AIDE, those of the user folder and
//! those of the project, offered with the completions of their language.

mod surround;

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem};
use aide_editor::{EditorAction, Snippet};
use aide_lsp::{CompletionItem, Inserts};
use aide_text::RopeExt;
use serde::Deserialize;
use std::cell::OnceCell;
use std::collections::BTreeMap;

const BUILTIN: &str = include_str!("snippets/builtin.toml");
const FILE: &str = "snippets.toml";
/// Languages of a table that is for every file.
const ANY: &str = "any";
const TEMPLATE: &str = r#"# Your snippets. Type the name of one in the editor and take it from the
# list with Tab; Tab then goes through the places to fill in.
#
# ["language".name]            several languages: ["c, cpp".name], every file: [any.name]
# $1, $2: places in the order of Tab     ${1:text}: a place with a text to start from
# ${1|one,two|}: a place that starts with the first choice     $0: where the caret ends
# $TM_FILENAME, $TM_FILENAME_BASE, $TM_DIRECTORY, $TM_LINE_NUMBER, $TM_SELECTED_TEXT, $CLIPBOARD
#
# A snippet named like one of AIDE replaces it; with an empty body it is gone.
#
# ["rust".todo]
# description = "a note for later"
# body = '''
# // TODO(${1:name}): $0'''
"#;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(default)]
    description: String,
    body: String,
}

/// Snippets by language and name.
#[derive(Debug, Default)]
struct Library(BTreeMap<String, BTreeMap<String, Entry>>);

impl Library {
    /// Adds the snippets of a file; those of the same name are replaced.
    fn add(&mut self, text: &str) -> Result<(), String> {
        let file: BTreeMap<String, BTreeMap<String, Entry>> = toml::from_str(text).map_err(|error| error.message().to_string())?;

        for (languages, entries) in file {
            for language in languages.split(',') {
                self.0.entry(language.trim().to_lowercase()).or_default().extend(entries.clone());
            }
        }

        Ok(())
    }

    fn of<'a>(&'a self, language: &str) -> impl Iterator<Item = (&'a String, &'a Entry)> {
        let own = self.0.get(language);
        let shared = self.0.get(ANY).into_iter().flatten().filter(move |(name, _)| !own.is_some_and(|own| own.contains_key(*name)));
        own.into_iter().flatten().chain(shared).filter(|(_, entry)| !entry.body.trim().is_empty())
    }

    fn get(&self, language: &str, name: &str) -> Option<&Entry> {
        self.of(language).find(|(known, _)| *known == name).map(|(_, entry)| entry)
    }
}

/// The snippets, read when they are first needed.
#[derive(Default)]
pub struct Snippets {
    library: OnceCell<Library>,
}

impl Ide {
    /// The files with snippets of the user, the later ones winning.
    fn snippet_files(&self) -> Vec<String> {
        let project = self.workspace.as_ref().map(|workspace| format!("{}/.aide/{FILE}", workspace.root));
        self.services.user_dir.iter().map(|dir| format!("{dir}/{FILE}")).chain(project).collect()
    }

    /// Every snippet, and what is wrong with the files.
    fn read_snippets(&self) -> (Library, Option<String>) {
        let mut library = Library::default();
        let mut problem = library.add(BUILTIN).err();

        for file in self.snippet_files() {
            let added = self.services.fs.read_to_string(&file).ok().map(|text| library.add(&text));

            if let Some(Err(error)) = added {
                problem = Some(format!("{file}: {error}"));
            }
        }

        (library, problem)
    }

    fn snippet_library(&self) -> &Library {
        self.editors.snippets.library.get_or_init(|| self.read_snippets().0)
    }

    fn snippet_language(&self) -> String {
        self.editors.active_document().and_then(|document| document.language.clone()).unwrap_or_default()
    }

    /// The snippets are read again after one of their files was saved.
    pub(crate) fn snippets_saved(&mut self, path: &str) {
        if !self.snippet_files().iter().any(|file| file == path) {
            return;
        }

        let (library, problem) = self.read_snippets();
        self.editors.snippets.library = OnceCell::from(library);

        if let Some(problem) = problem {
            self.set_status(problem);
        }
    }

    /// The snippets of the active file as completion items.
    pub(crate) fn snippet_completions(&self) -> Vec<CompletionItem> {
        let item = |(name, entry): (&String, &Entry)| CompletionItem {
            inserts: Inserts::Snippet,
            label: name.clone(),
            detail: entry.description.clone(),
            kind: "snippet",
            insert_text: entry.body.clone(),
            edit: None,
            // After what the file and the language server have to offer.
            sort_text: format!("~{name}"),
            filter_text: name.clone(),
            extra_edits: Vec::new(),
            resolve: None,
        };
        self.snippet_library().of(&self.snippet_language()).map(item).collect()
    }

    /// Rows of the Insert Snippet popup.
    pub(crate) fn snippet_items(&self, query: &str) -> Vec<PopupItem> {
        let language = self.snippet_language();
        // A match in the name counts for more than one in the description.
        let rank = |(name, entry): &(&String, &Entry)| {
            let score = |text: &str| aide_workspace::fuzzy_score(query, text).map(|found| -found.score);
            score(name).map(|score| (0, score)).or_else(|| score(&entry.description).map(|score| (1, score)))
        };
        let mut found: Vec<_> = self.snippet_library().of(&language).filter_map(|snippet| Some((rank(&snippet)?, snippet))).collect();
        found.sort_by_key(|(rank, _)| *rank);
        found
            .into_iter()
            .map(|(_, snippet)| snippet)
            .map(|(name, entry)| PopupItem { label: name.clone(), detail: entry.description.clone(), action: PopupAction::Snippet(name.clone()) })
            .collect()
    }

    fn snippet_variable(&self, name: &str, clipboard: &str) -> Option<String> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let path = document.path.as_deref().unwrap_or("untitled");
        let file = aide_workspace::file_name_of(path);
        let selection = view.selections.primary();

        Some(match name {
            "TM_FILENAME" => file.to_string(),
            "TM_FILENAME_BASE" => file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_string(),
            "TM_DIRECTORY" => path.rsplit_once('/').map_or("", |(folder, _)| folder).to_string(),
            "TM_LINE_NUMBER" => (document.rope().offset_to_point(selection.head).line + 1).to_string(),
            "TM_SELECTED_TEXT" => document.rope().slice(selection.start()..selection.end()).to_string(),
            "CLIPBOARD" => clipboard.to_string(),
            _ => return None,
        })
    }

    /// Puts text with places to fill in at the carets, written as in a
    /// snippet, in place of the `typed` characters before each.
    pub(crate) fn insert_template(&mut self, body: &str, typed: usize) {
        let snippet = Snippet::parse(body, &|variable| self.snippet_variable(variable, ""));
        self.edit(EditorAction::InsertSnippet { snippet, typed });
    }

    /// Puts the snippet `name` at the carets, in place of the `typed`
    /// characters before each.
    pub fn insert_snippet(&mut self, name: &str, typed: usize) -> Result<(), String> {
        self.editors.active.ok_or("no file is open")?;
        let clipboard = self.services.clipboard.get().unwrap_or_default().replace("\r\n", "\n");
        let language = self.snippet_language();
        let entry = self.snippet_library().get(&language, name).ok_or_else(|| format!("there is no snippet `{name}` for this file"))?;
        let snippet = Snippet::parse(&entry.body, &|variable| self.snippet_variable(variable, &clipboard));
        self.edit(EditorAction::InsertSnippet { snippet, typed });
        Ok(())
    }

    /// Opens the user's `snippets.toml`, which is made with an
    /// explanation when there is none.
    pub fn edit_snippets(&mut self) -> Result<(), String> {
        let dir = self.services.user_dir.clone().ok_or("no user directory is available")?;
        let file = format!("{dir}/{FILE}");

        if self.services.fs.stat(&file).is_err() {
            let written = self.services.fs.create_dir_all(&dir).and_then(|_| self.services.fs.write(&file, TEMPLATE.as_bytes()));
            written.map_err(|error| error.to_string())?;
        }

        self.open_file(&file).map(|_| ()).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide(fs: MemoryFs) -> Ide {
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    fn type_text(ide: &mut Ide, text: &str) {
        for letter in text.chars() {
            ide.handle_input(InputEvent::Key(KeyPress { key: Key::Char(letter), modifiers: Modifiers::NONE, text: Some(letter.to_string()) }));
        }
    }

    fn tab(ide: &mut Ide) {
        ide.handle_input(InputEvent::Key(KeyPress { key: Key::Tab, modifiers: Modifiers::NONE, text: None }));
    }

    fn text(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().buffer().text()
    }

    #[test]
    fn the_snippets_of_aide_are_well_formed() {
        let (library, problem) = ide(MemoryFs::new().with_file("/w/a.rs", "")).read_snippets();
        assert_eq!(problem, None);

        for (name, entry) in library.0.values().flatten() {
            let shown = Snippet::parse(&entry.body, &|_| Some("x".into())).preview();
            assert!(!entry.description.is_empty() && !shown.contains("${") && !shown.contains("$0"), "{name}: {shown}");
        }

        assert!(library.get("c", "for").is_some() && library.get("cpp", "for").is_some(), "one table for two languages");
    }

    #[test]
    fn a_snippet_is_taken_from_the_completions_and_filled_in() {
        let mut ide = ide(MemoryFs::new().with_file("/w/a.rs", ""));
        type_text(&mut ide, "for");
        let chosen = ide.lsp.completion.as_ref().and_then(|completion| completion.chosen()).unwrap();
        assert_eq!((chosen.label.as_str(), chosen.kind), ("for", "snippet"));
        tab(&mut ide);
        type_text(&mut ide, "n");
        ide.lsp.completion = None;
        tab(&mut ide);
        type_text(&mut ide, "list");
        ide.lsp.completion = None;
        tab(&mut ide);
        type_text(&mut ide, "x");
        assert_eq!(text(&ide), "for n in list {\n    x\n}");
    }

    #[test]
    fn the_users_snippets_replace_those_of_aide() {
        let user = "[\"rust\".fn]\nbody = 'fn $TM_FILENAME_BASE()'\n[\"rust\".for]\nbody = ''\n[any.hi]\nbody = 'hello $TM_SELECTED_TEXT!'\n";
        let mut ide = ide(MemoryFs::new().with_file("/w/a.rs", "you").with_file("/user/snippets.toml", user));
        ide.edit(EditorAction::SelectAll);
        ide.insert_snippet("hi", 0).unwrap();
        assert_eq!(text(&ide), "hello you!");
        ide.edit(EditorAction::SelectAll);
        ide.run_command("editor.insert_snippet", serde_json::Value::Null).unwrap();
        let popup = ide.popup.as_ref().unwrap();
        assert!(popup.items.iter().any(|item| item.label == "hi") && !popup.items.iter().any(|item| item.label == "for"));
        ide.close_popup();
        ide.insert_snippet("fn", 0).unwrap();
        assert_eq!((text(&ide).as_str(), ide.insert_snippet("for", 0).is_err()), ("fn a()", true));
        ide.services.fs.write("/w/.aide/snippets.toml", b"[any.hi]\nbody = 3\n").unwrap();
        ide.snippets_saved("/w/.aide/snippets.toml");
        assert!(ide.status.starts_with("/w/.aide/snippets.toml: "), "{}", ide.status);
        assert_eq!(ide.snippet_items("hi").first().map(|item| item.label.as_str()), Some("hi"), "the other file still counts");
    }

    #[test]
    fn the_file_for_ones_own_snippets_explains_itself() {
        let mut ide = ide(MemoryFs::new().with_file("/w/a.rs", ""));
        ide.edit_snippets().unwrap();
        assert!(text(&ide).starts_with("# Your snippets"));
        let example: String = TEMPLATE.lines().skip_while(|line| !line.contains(".todo]")).map(|line| format!("{}\n", line.trim_start_matches("# "))).collect();
        assert_eq!(Library::default().add(&example), Ok(()), "its example can be used as it is");
    }
}
