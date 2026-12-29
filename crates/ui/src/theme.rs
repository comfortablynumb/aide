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
    /// Background and text of a bar that asks for a decision.
    pub notice_bg: Color,
    pub notice_text: Color,
    pub info: Color,
    pub success: Color,
    pub gutter_text: Color,
    pub ruler: Color,
    /// Highlight scope (or scope prefix) to colour.
    pub syntax: BTreeMap<String, Color>,
}

fn colors(scopes: &[(&str, u32)]) -> BTreeMap<String, Color> {
    scopes.iter().map(|(scope, value)| (scope.to_string(), Color::hex(*value))).collect()
}

/// Highlight colours of the light theme.
fn light_syntax() -> BTreeMap<String, Color> {
    colors(&[
        ("keyword", 0x8a3ab9),
        ("string", 0x2f7d32),
        ("escape", 0xa8500f),
        ("comment", 0x7b828c),
        ("number", 0x0f6cbd),
        ("constant", 0x86308a),
        ("function", 0x1557b0),
        ("function.macro", 0x0b6e99),
        ("type", 0x1f2328),
        ("type.builtin", 0x8a3ab9),
        ("type.user", 0x0e7490),
        ("namespace", 0x6b6414),
        ("constructor", 0x1f2328),
        ("property", 0x86308a),
        ("attribute", 0x6b6414),
        ("label", 0x0b7276),
        ("operator", 0x40464f),
        ("punctuation", 0x40464f),
        ("variable.parameter", 0x95500c),
        ("variable.builtin", 0x8a3ab9),
    ])
}

/// Highlight colours of the dark theme.
fn dark_syntax() -> BTreeMap<String, Color> {
    colors(&[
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
    ])
}

impl Theme {
    /// Names of the built-in themes, the default first.
    pub const NAMES: [&'static str; 2] = ["dark", "light"];

    /// The built-in theme of that name; dark for any other.
    pub fn named(name: &str) -> Self {
        if name == "light" {
            Self::light()
        } else {
            Self::dark()
        }
    }

    /// Whether text is dark on a light background.
    pub fn is_light(&self) -> bool {
        let Color { r, g, b, .. } = self.editor_bg;
        u32::from(r) + u32::from(g) + u32::from(b) > 3 * 128
    }

    /// A colour picked for a dark background, made to stand out on the
    /// one of this theme.
    pub fn readable(&self, color: Color) -> Color {
        let darker = |part: u8| (u16::from(part) * 5 / 8) as u8;

        if self.is_light() {
            Color { r: darker(color.r), g: darker(color.g), b: darker(color.b), a: color.a }
        } else {
            color
        }
    }

    /// Built-in light theme.
    pub fn light() -> Self {
        Self {
            name: "AIDE Light".to_string(),
            editor_bg: Color::hex(0xffffff),
            panel_bg: Color::hex(0xf3f4f6),
            toolbar_bg: Color::hex(0xf3f4f6),
            popup_bg: Color::hex(0xf8f9fa),
            border: Color::hex(0xd5d8dd),
            separator: Color::hex(0xbfc4cc),
            text: Color::hex(0x1f2328),
            text_dim: Color::hex(0x656c76),
            selection: Color::hex(0xb5d5fb),
            line_highlight: Color::hex(0xeff4fb),
            caret: Color::hex(0x000000),
            accent: Color::hex(0x2b6be4),
            hover: Color::hex(0xdfe2e7),
            hot: Color::rgba(0, 0, 0, 18),
            pressed: Color::rgba(0, 0, 0, 44),
            error: Color::hex(0xc62f3e),
            warning: Color::hex(0x946200),
            notice_bg: Color::hex(0xffefa6),
            notice_text: Color::hex(0x1f1900),
            info: Color::hex(0x1a66c9),
            success: Color::hex(0x2a7d3c),
            gutter_text: Color::hex(0x959ca6),
            ruler: Color::hex(0xe3e6ea),
            syntax: light_syntax(),
        }
    }

    /// Built-in dark theme.
    pub fn dark() -> Self {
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
            notice_bg: Color::hex(0xf7e6a1),
            notice_text: Color::hex(0x1f1900),
            info: Color::hex(0x56a8f5),
            success: Color::hex(0x5fad65),
            gutter_text: Color::hex(0x4b5059),
            ruler: Color::hex(0x313438),
            syntax: dark_syntax(),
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
    fn both_themes_colour_the_same_scopes_and_can_be_read() {
        let (dark, light) = (Theme::named("dark"), Theme::named("light"));
        assert!(dark.syntax.keys().eq(light.syntax.keys()));
        assert!(light.is_light() && !dark.is_light() && Theme::NAMES.len() == 2);
        let brightness = |color: Color| (u32::from(color.r) * 3 + u32::from(color.g) * 6 + u32::from(color.b)) / 10;

        for theme in [&dark, &light] {
            let texts = theme.syntax.values().chain([&theme.text, &theme.text_dim, &theme.error, &theme.warning, &theme.success]);
            let ground = brightness(theme.editor_bg);
            assert!(texts.into_iter().all(|color| brightness(*color).abs_diff(ground) > 75), "{}", theme.name);
        }

        let folder = Color::hex(0xc9a55a);
        assert_eq!(dark.readable(folder), folder);
        assert!(brightness(light.readable(folder)) < brightness(folder));
    }

    #[test]
    fn round_trips_through_toml() {
        let theme = Theme::dark();
        let text = toml::to_string(&theme).unwrap();
        assert_eq!(Theme::from_toml(&text).unwrap(), theme);
    }
}
