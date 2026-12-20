use crate::color::Color;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Colours of the whole IDE. Themes are pure data and load from TOML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub editor_bg: Color,
    pub panel_bg: Color,
    pub toolbar_bg: Color,
    pub popup_bg: Color,
    pub border: Color,
    /// Lines drawn on a panel or toolbar to group what is on it.
    pub separator: Color,
    pub text: Color,
    pub text_dim: Color,
    pub selection: Color,
    pub line_highlight: Color,
    pub caret: Color,
    pub accent: Color,
    pub hover: Color,
    /// Laid over a button or row while the mouse is on it.
    pub hot: Color,
    /// Laid over a control while the mouse button is held on it.
    pub pressed: Color,
    pub error: Color,
    pub warning: Color,
    pub info: Color,
    pub success: Color,
    pub gutter_text: Color,
    pub ruler: Color,
    /// Highlight scope (or scope prefix) to colour.
    pub syntax: BTreeMap<String, Color>,
}

impl Theme {
    /// Built-in dark theme.
    pub fn dark() -> Self {
        let syntax = [
            ("keyword", 0xcf8e6d),
            ("string", 0x6aab73),
            ("escape", 0xcf8e6d),
            ("comment", 0x7a7e85),
            ("number", 0x2aacb8),
            ("constant", 0xc77dbb),
            ("function", 0x56a8f5),
            ("function.macro", 0x57aaf7),
            ("type", 0xbcbec4),
            ("type.builtin", 0xcf8e6d),
            ("type.user", 0x79b8c9),
            ("namespace", 0xb3ae60),
            ("constructor", 0xbcbec4),
            ("property", 0xc77dbb),
            ("attribute", 0xb3ae60),
            ("label", 0x20999d),
            ("operator", 0xbcbec4),
            ("punctuation", 0xbcbec4),
            ("variable.parameter", 0xd5a97b),
            ("variable.builtin", 0xcf8e6d),
        ];

        Self {
            name: "AIDE Dark".to_string(),
            editor_bg: Color::hex(0x1e1f22),
            panel_bg: Color::hex(0x2b2d30),
            toolbar_bg: Color::hex(0x2b2d30),
            popup_bg: Color::hex(0x2b2d30),
            border: Color::hex(0x1e1f22),
            separator: Color::hex(0x5a5d63),
            text: Color::hex(0xbcbec4),
            text_dim: Color::hex(0x6f737a),
            selection: Color::hex(0x214283),
            line_highlight: Color::hex(0x26282e),
            caret: Color::hex(0xced0d6),
            accent: Color::hex(0x3574f0),
            hover: Color::hex(0x393b40),
            hot: Color::rgba(255, 255, 255, 22),
            pressed: Color::rgba(0, 0, 0, 96),
            error: Color::hex(0xf75464),
            warning: Color::hex(0xf2c55c),
            info: Color::hex(0x56a8f5),
            success: Color::hex(0x5fad65),
            gutter_text: Color::hex(0x4b5059),
            ruler: Color::hex(0x313438),
            syntax: syntax.iter().map(|(scope, value)| (scope.to_string(), Color::hex(*value))).collect(),
        }
    }

    pub fn from_toml(source: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(source)
    }

    /// Colour for a highlight scope, falling back along the dotted prefix:
    /// `function.method` uses `function` when it has no entry of its own.
    pub fn syntax_color(&self, scope: &str) -> Color {
        let mut candidate = scope;

        loop {
            if let Some(color) = self.syntax.get(candidate) {
                return *color;
            }

            match candidate.rfind('.') {
                Some(index) => candidate = &candidate[..index],
                None => return self.text,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_along_scope_prefix() {
        let theme = Theme::dark();
        assert_eq!(theme.syntax_color("function.method"), theme.syntax_color("function"));
        assert_ne!(theme.syntax_color("function.macro"), theme.text);
        assert_eq!(theme.syntax_color("unknown.scope"), theme.text);
        assert_eq!(theme.syntax_color(""), theme.text);
    }

    #[test]
    fn round_trips_through_toml() {
        let theme = Theme::dark();
        let text = toml::to_string(&theme).unwrap();
        assert_eq!(Theme::from_toml(&text).unwrap(), theme);
    }
}
