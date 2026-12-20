use crate::spec::{ToolInfo, ToolsetInfo};

/// Thread-safe snapshot of what a registry offers, for servers that answer
/// discovery requests off the UI thread.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    pub toolsets: Vec<ToolsetInfo>,
    pub tools: Vec<ToolInfo>,
}

impl Catalog {
    pub fn get(&self, name: &str) -> Option<&ToolInfo> {
        self.tools.iter().find(|info| info.name == name)
    }

    pub fn toolset(&self, name: &str) -> Option<&ToolsetInfo> {
        self.toolsets.iter().find(|toolset| toolset.name == name)
    }

    /// Tools of one toolset, in name order.
    pub fn tools_in<'a>(&'a self, toolset: &'a str) -> impl Iterator<Item = &'a ToolInfo> + 'a {
        self.tools.iter().filter(move |info| toolset_of(&info.name) == toolset)
    }

    /// Keyword search over names, titles and descriptions; every word must match.
    pub fn search(&self, query: &str) -> Vec<&ToolInfo> {
        let words = query_words(query);
        self.tools.iter().filter(|info| matches_words(info, &words)).collect()
    }
}

/// The toolset part of a qualified `toolset.tool` name.
pub fn toolset_of(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

pub(crate) fn query_words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

pub(crate) fn matches_words(info: &ToolInfo, words: &[String]) -> bool {
    let haystack = format!("{} {} {}", info.name, info.title.as_deref().unwrap_or(""), info.description).to_lowercase();
    words.iter().all(|word| haystack.contains(word))
}
