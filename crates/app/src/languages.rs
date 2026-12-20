use aide_lang::SharedLanguage;
use aide_syntax::Grammar;
use aide_workspace::{LanguageConfig, LanguageRegistry};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A registered language: its bundle and compiled grammar.
#[derive(Clone)]
pub struct LanguageEntry {
    pub support: SharedLanguage,
    pub grammar: Arc<Grammar>,
}

/// All language bundles known to the IDE.
#[derive(Default)]
pub struct Languages {
    registry: LanguageRegistry,
    entries: BTreeMap<String, LanguageEntry>,
}

impl Languages {
    /// The three built-in bundles: Rust, Go and C.
    pub fn builtin() -> Self {
        let mut languages = Self::default();
        languages.register(Arc::new(aide_lang_rust::RustLanguage));
        languages.register(Arc::new(aide_lang_go::GoLanguage));
        languages.register(Arc::new(aide_lang_c::CLanguage));
        languages
    }

    /// Adds a bundle; a bundle whose grammar fails to load is skipped.
    pub fn register(&mut self, support: SharedLanguage) {
        let config = support.config();

        if let Ok(grammar) = Grammar::new(support.grammar()) {
            self.entries.insert(config.name().to_string(), LanguageEntry { support, grammar: Arc::new(grammar) });
            self.registry.register(config);
        }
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

    pub fn entry(&self, name: &str) -> Option<&LanguageEntry> {
        self.entries.get(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_languages_resolve_by_path() {
        let languages = Languages::builtin();
        assert_eq!(languages.config_for_path("/w/src/main.rs").unwrap().name(), "rust");
        assert_eq!(languages.config_for_path("/w/main.go").unwrap().name(), "go");
        assert_eq!(languages.config_for_path("/w/lib.h").unwrap().name(), "c");
        assert!(languages.entry("go").is_some());
        assert!(languages.config_for_path("/w/readme.md").is_none());
    }
}
