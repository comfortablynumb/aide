use crate::language::IndentStyle;
use crate::paths::file_name_of;
use crate::settings::SettingsPatch;

/// Parsed `.editorconfig`: sections in file order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditorConfig {
    pub root: bool,
    sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq)]
struct Section {
    pattern: String,
    patch: SettingsPatch,
}

impl EditorConfig {
    /// Settings for `path`; later matching sections override earlier ones.
    pub fn patch_for(&self, path: &str) -> SettingsPatch {
        let mut patch = SettingsPatch::default();

        for section in &self.sections {
            if pattern_matches(&section.pattern, file_name_of(path)) {
                patch.merge(&section.patch);
            }
        }

        patch
    }
}

/// Parses the subset of EditorConfig that maps to editor settings.
pub fn parse_editorconfig(source: &str) -> EditorConfig {
    let mut config = EditorConfig::default();

    for line in source.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        if let Some(pattern) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            config.sections.push(Section { pattern: pattern.to_string(), patch: SettingsPatch::default() });
            continue;
        }

        if let Some((key, value)) = line.split_once('=') {
            apply_pair(&mut config, &key.trim().to_lowercase(), &value.trim().to_lowercase());
        }
    }

    config
}

fn apply_pair(config: &mut EditorConfig, key: &str, value: &str) {
    let Some(section) = config.sections.last_mut() else {
        config.root = key == "root" && value == "true";
        return;
    };
    let patch = &mut section.patch;

    match key {
        "indent_style" if value == "tab" => patch.indent_style = Some(IndentStyle::Tabs),
        "indent_style" if value == "space" => patch.indent_style = Some(IndentStyle::Spaces),
        "indent_size" | "tab_width" => patch.indent_width = value.parse().ok().or(patch.indent_width),
        "trim_trailing_whitespace" => patch.trim_trailing_whitespace = value.parse().ok(),
        "insert_final_newline" => patch.insert_final_newline = value.parse().ok(),
        "max_line_length" => patch.rulers = value.parse().ok().map(|column| vec![column]),
        _ => {}
    }
}

/// Matches `*`, `*.ext`, `*.{a,b}` and exact names against a file name.
fn pattern_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.rsplit('/').next().unwrap_or(pattern);

    if let (Some(open), Some(close)) = (pattern.find('{'), pattern.rfind('}')) {
        let (prefix, suffix) = (&pattern[..open], &pattern[close + 1..]);
        return pattern[open + 1..close].split(',').any(|option| crate::paths::glob_match(&format!("{prefix}{option}{suffix}"), name));
    }

    crate::paths::glob_match(pattern, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "root = true\n\n[*]\nindent_style = space\nindent_size = 2\n\n[*.{go,mk}]\nindent_style = tab\n\n[Makefile]\nindent_size = 8\n";

    #[test]
    fn applies_sections_in_order() {
        let config = parse_editorconfig(SOURCE);
        assert!(config.root);
        let rust = config.patch_for("/w/src/main.rs");
        assert_eq!(rust.indent_style, Some(IndentStyle::Spaces));
        assert_eq!(rust.indent_width, Some(2));
        let go = config.patch_for("/w/main.go");
        assert_eq!(go.indent_style, Some(IndentStyle::Tabs));
        assert_eq!(config.patch_for("/w/Makefile").indent_width, Some(8));
    }

    #[test]
    fn ignores_comments_and_unknown_keys() {
        let config = parse_editorconfig("# c\n[*]\ncharset = utf-8\nmax_line_length = 100\n");
        assert_eq!(config.patch_for("a.c").rulers, Some(vec![100]));
    }
}
