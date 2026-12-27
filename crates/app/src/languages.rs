use aide_lang::SharedLanguage;
use aide_syntax::Grammar;
use aide_workspace::{extension_of, FileIndex, LanguageConfig, LanguageRegistry};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// A registered language. Its grammar is compiled when a file needs it:
/// that takes milliseconds and memory, and most projects need one.
struct LanguageEntry {
    support: SharedLanguage,
    grammar: OnceLock<Option<Arc<Grammar>>>,
}

/// All language bundles known to the IDE.
#[derive(Default)]
pub struct Languages {
    registry: LanguageRegistry,
    entries: BTreeMap<String, LanguageEntry>,
}

/// Whether a header without a file of its name belongs to C++: more of
/// the sources around it do.
fn mostly_cpp(index: &FileIndex) -> bool {
    let of = |kinds: &[&str]| index.files().filter(|file| kinds.contains(&extension_of(file).as_str())).count();
    of(&["cpp", "cc", "cxx"]) > of(&["c"])
}

impl Languages {
    /// The built-in bundles: Rust, Go, C and C++.
    pub fn builtin() -> Self {
        let mut languages = Self::default();
        languages.register(Arc::new(aide_lang_rust::RustLanguage));
        languages.register(Arc::new(aide_lang_go::GoLanguage));
        languages.register(Arc::new(aide_lang_c::CLanguage));
        languages.register(Arc::new(aide_lang_c::CppLanguage));
        languages
    }

    pub fn register(&mut self, support: SharedLanguage) {
        let config = support.config();
        self.entries.insert(config.name().to_string(), LanguageEntry { support, grammar: OnceLock::new() });
        self.registry.register(config);
    }

    pub fn registry(&self) -> &LanguageRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut LanguageRegistry {
        &mut self.registry
    }

    pub fn config_for_path(&self, path: &str) -> Option<&LanguageConfig> {
        self.registry.for_path(path)
    }

    /// The language of a file in a project. A `.h` file says nothing about
    /// being C or C++, so the sources of the project do.
    pub fn config_in(&self, path: &str, index: Option<&FileIndex>) -> Option<&LanguageConfig> {
        match index.filter(|_| extension_of(path) == "h").is_some_and(mostly_cpp) {
            true => self.registry.get("cpp"),
            false => self.config_for_path(path),
        }
    }

    pub fn support(&self, name: &str) -> Option<&SharedLanguage> {
        self.entries.get(name).map(|entry| &entry.support)
    }

    /// The compiled grammar of a language; `None` when it does not load.
    pub fn grammar(&self, name: &str) -> Option<Arc<Grammar>> {
        let entry = self.entries.get(name)?;
        entry.grammar.get_or_init(|| Grammar::new(entry.support.grammar()).ok().map(Arc::new)).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_workspace::ScanEntry;

    #[test]
    fn builtin_languages_resolve_by_path() {
        let languages = Languages::builtin();
        assert_eq!(languages.config_for_path("/w/src/main.rs").unwrap().name(), "rust");
        assert_eq!(languages.config_for_path("/w/main.go").unwrap().name(), "go");
        assert_eq!(languages.config_for_path("/w/lib.h").unwrap().name(), "c");
        assert_eq!(languages.config_for_path("/w/shape.hpp").unwrap().name(), "cpp");
        assert!(["rust", "go", "c", "cpp"].iter().all(|name| languages.grammar(name).is_some()));
        assert!(languages.config_for_path("/w/readme.md").is_none());
    }

    #[test]
    fn a_header_is_of_the_language_most_sources_are_in() {
        let languages = Languages::builtin();
        let name = |files: &[&str]| {
            let entries: Vec<ScanEntry> = files.iter().map(|file| ScanEntry { path: file.to_string(), is_dir: false }).collect();
            let mut index = FileIndex::default();
            index.insert_all(&entries);
            languages.config_in("/w/a.h", Some(&index)).unwrap().name().to_string()
        };
        assert_eq!(name(&["/w/a.h", "/w/a.cpp"]), "cpp");
        assert_eq!(name(&["/w/a.h", "/w/a.c", "/w/b.c", "/w/c.cc"]), "c");
        assert_eq!(name(&["/w/a.h"]), "c");
        assert_eq!(languages.config_in("/w/a.h", None).unwrap().name(), "c");
    }
}
