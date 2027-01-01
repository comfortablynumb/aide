use crate::editorconfig::EditorConfig;
use crate::error::WorkspaceError;
use crate::indent::Indent;
use crate::language::{IndentStyle, LanguageConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Fully resolved editor settings for one file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EditorSettings {
    pub indent_style: IndentStyle,
    pub indent_width: usize,
    /// Indent a file the way its text is.
    pub detect_indentation: bool,
    pub rulers: Vec<usize>,
    pub trim_trailing_whitespace: bool,
    pub insert_final_newline: bool,
    pub format_on_save: bool,
    pub comment_line: Option<String>,
    pub auto_pairs: Vec<String>,
    pub font_size: f32,
    pub line_numbers: bool,
    /// Parameter names and types from the language server, between the text.
    pub inlay_hints: bool,
    /// Colour names by what the language server says they are.
    pub semantic_highlighting: bool,
    /// Usage counts after function declarations.
    pub code_vision: bool,
    /// Lines at every level of indentation.
    pub indent_guides: bool,
    /// Dots for spaces and arrows for tabs.
    pub show_whitespace: bool,
    /// Show lines wider than the window on several rows.
    pub word_wrap: bool,
    /// Show the file in small beside the scroll bar.
    pub minimap: bool,
    /// Keep the first lines of the blocks in view at the top.
    pub sticky_scroll: bool,
    /// Show the path of the file and the blocks around the caret.
    pub breadcrumbs: bool,
    /// Show files clicked in the Project tree in one tab that is used again.
    pub preview_tabs: bool,
    /// Ask CMake or make how C and C++ files are compiled, for clangd.
    pub build_flags: bool,
    /// Save when the window loses the keyboard.
    pub auto_save: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            indent_style: IndentStyle::Spaces,
            indent_width: 4,
            detect_indentation: true,
            rulers: Vec::new(),
            trim_trailing_whitespace: false,
            insert_final_newline: true,
            format_on_save: false,
            comment_line: None,
            auto_pairs: ["()", "[]", "{}", "\"\""].iter().map(|pair| pair.to_string()).collect(),
            font_size: 14.0,
            line_numbers: true,
            inlay_hints: true,
            semantic_highlighting: true,
            code_vision: true,
            indent_guides: true,
            show_whitespace: false,
            word_wrap: false,
            minimap: true,
            sticky_scroll: true,
            breadcrumbs: true,
            preview_tabs: false,
            build_flags: true,
            auto_save: false,
        }
    }
}

impl EditorSettings {
    /// One indentation step as text.
    pub fn indent_unit(&self) -> String {
        self.indent().fill(self.indent_width)
    }

    pub fn indent(&self) -> Indent {
        Indent { style: self.indent_style, width: self.indent_width }
    }
}

/// A partial override; `None` leaves the lower layer's value in place.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SettingsPatch {
    pub indent_style: Option<IndentStyle>,
    pub indent_width: Option<usize>,
    pub detect_indentation: Option<bool>,
    pub rulers: Option<Vec<usize>>,
    pub trim_trailing_whitespace: Option<bool>,
    pub insert_final_newline: Option<bool>,
    pub format_on_save: Option<bool>,
    pub comment_line: Option<String>,
    pub auto_pairs: Option<Vec<String>>,
    pub font_size: Option<f32>,
    pub line_numbers: Option<bool>,
    pub inlay_hints: Option<bool>,
    pub semantic_highlighting: Option<bool>,
    pub code_vision: Option<bool>,
    pub indent_guides: Option<bool>,
    pub show_whitespace: Option<bool>,
    pub word_wrap: Option<bool>,
    pub minimap: Option<bool>,
    pub sticky_scroll: Option<bool>,
    pub breadcrumbs: Option<bool>,
    pub preview_tabs: Option<bool>,
    pub build_flags: Option<bool>,
    pub auto_save: Option<bool>,
}

macro_rules! overlay {
    ($target:expr, $patch:expr, [$($field:ident),*]) => {
        $(if let Some(value) = &$patch.$field { $target.$field = Some(value.clone()); })*
    };
}

macro_rules! assign {
    ($target:expr, $patch:expr, [$($field:ident),*]) => {
        $(if let Some(value) = &$patch.$field { $target.$field = value.clone(); })*
    };
}

impl SettingsPatch {
    /// Overlays `other` on top of this patch.
    pub fn merge(&mut self, other: &SettingsPatch) {
        overlay!(
            self,
            other,
            [
                indent_style,
                indent_width,
                detect_indentation,
                rulers,
                trim_trailing_whitespace,
                insert_final_newline,
                format_on_save,
                comment_line,
                auto_pairs,
                font_size,
                line_numbers,
                inlay_hints,
                semantic_highlighting,
                code_vision,
                indent_guides,
                show_whitespace,
                word_wrap,
                minimap,
                sticky_scroll,
                breadcrumbs,
                preview_tabs,
                build_flags,
                auto_save
            ]
        );
    }

    pub fn apply_to(&self, settings: &mut EditorSettings) {
        assign!(
            settings,
            self,
            [
                indent_style,
                indent_width,
                detect_indentation,
                rulers,
                trim_trailing_whitespace,
                insert_final_newline,
                format_on_save,
                auto_pairs,
                font_size,
                line_numbers,
                inlay_hints,
                semantic_highlighting,
                code_vision,
                indent_guides,
                show_whitespace,
                word_wrap,
                minimap,
                sticky_scroll,
                breadcrumbs,
                preview_tabs,
                build_flags,
                auto_save
            ]
        );

        if self.comment_line.is_some() {
            settings.comment_line = self.comment_line.clone();
        }
    }

    fn from_language(config: &LanguageConfig) -> Self {
        Self {
            indent_style: Some(config.indent.style),
            indent_width: Some(config.indent.width),
            rulers: Some(config.editor.rulers.clone()),
            trim_trailing_whitespace: Some(config.editor.trim_trailing_whitespace),
            format_on_save: Some(config.format.on_save),
            comment_line: config.editor.comment_line.clone(),
            auto_pairs: Some(config.editor.auto_pairs.clone()).filter(|pairs| !pairs.is_empty()),
            ..Self::default()
        }
    }
}

/// The `[debug]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DebugSettings {
    /// Debug adapter command and arguments, replacing auto-detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<Vec<String>>,
    /// When panics and exceptions stop the program: `uncaught` (default),
    /// `all` or `off`. Only read from the user's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exceptions: Option<String>,
}

/// The `[language_servers]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LanguageServerSettings {
    /// Minutes without use after which the language servers are stopped
    /// until the IDE is used again (default 30); 0 keeps them running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_minutes: Option<u64>,
}

/// The `[agent]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentSettings {
    /// Command and arguments of the coding agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// The command is the agent's own program, to run in a terminal in
    /// the Agent tab (default false: it speaks the protocol).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<bool>,
    /// Show the agent's file changes as diffs to accept or reject
    /// (default true); false writes them at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_edits: Option<bool>,
    /// Command that reads a question from its standard input and prints
    /// the answer; it drafts commit messages (default: Claude or Codex,
    /// when installed). Only read from the user's settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_command: Option<Vec<String>>,
}

/// The `[terminal]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TerminalSettings {
    /// Command and arguments of the shell; it must read commands from stdin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<Vec<String>>,
    /// Command and arguments of the shell in the terminal tabs, for the
    /// keyboard (default: PowerShell on Windows, else `$SHELL`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Vec<String>>,
}

/// The `[run]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RunSettings {
    /// Run programs in a terminal, where they can be typed to (default
    /// true); false reads them through pipes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<bool>,
    /// Commands by file extension that run a file, in place of the known
    /// interpreters; `{file}` is the file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, String>,
}

/// A `[servers.LANGUAGE]` section: the language server of a language.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ServerSettings {
    /// The program and its arguments; an empty list for no server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// Extensions of the files of a language AIDE does not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    /// What the protocol calls the language, if that is another name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_id: Option<String>,
    /// What the server is told when it asks for its settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<toml::Table>,
    /// What it is given when it starts: its `initializationOptions`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<toml::Table>,
}

/// The `[sql]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SqlSettings {
    /// What SQL files are coloured as: `standard`, `postgresql`, `mysql`,
    /// `sqlite` or `sqlserver`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,
}

/// The `[local_history]` section of a settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LocalHistorySettings {
    /// Keep the text of files before they change (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// For how many days (default 30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u64>,
}

/// The `[git]` section of the user's settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GitSettings {
    /// Show the two versions of a changed file beside each other in the
    /// Git tool window (default false: in one column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_by_side: Option<bool>,
    /// After a push, ask GitHub how the checks of the commit go until they
    /// have ended (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch_ci: Option<bool>,
}

/// The `[check]` section of the user's settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CheckSettings {
    /// Run the linter of a file when it is saved (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_save: Option<bool>,
    /// Commands by file extension, in place of the known linters;
    /// `{file}` is the saved file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, String>,
}

/// The `[code_font]` section of the user's settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CodeFont {
    /// Name of an installed font; the default one when missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// Its file, written by AIDE so that it need not be looked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// The `[updates]` section of the user's settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UpdateSettings {
    /// Look once a day whether a newer AIDE was released (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<bool>,
}

/// The `[notifications]` section of the user's settings file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotificationSettings {
    /// Tell with a notification of the system what happens while another
    /// program is in front (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// A `settings.toml`, used for both the user file and `.aide/settings.toml`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SettingsFile {
    #[serde(default)]
    pub editor: SettingsPatch,
    /// Per-language overrides: `[language.go]`.
    #[serde(default)]
    pub language: BTreeMap<String, SettingsPatch>,
    /// Keymap preset: `default`, `vscode` or `emacs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keymap: Option<String>,
    /// Colour theme: `dark`, `light` or `system`. Only read from the user's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default)]
    pub code_font: CodeFont,
    #[serde(default)]
    pub updates: UpdateSettings,
    #[serde(default)]
    pub notifications: NotificationSettings,
    #[serde(default)]
    pub debug: DebugSettings,
    #[serde(default)]
    pub language_servers: LanguageServerSettings,
    #[serde(default)]
    pub agent: AgentSettings,
    #[serde(default)]
    pub terminal: TerminalSettings,
    #[serde(default)]
    pub run: RunSettings,
    #[serde(default)]
    pub sql: SqlSettings,
    #[serde(default)]
    pub local_history: LocalHistorySettings,
    #[serde(default)]
    pub git: GitSettings,
    #[serde(default)]
    pub check: CheckSettings,
    /// Language servers by language: `[servers.python]`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub servers: BTreeMap<String, ServerSettings>,
}

impl SettingsFile {
    pub fn parse(source: &str, origin: &str) -> Result<Self, WorkspaceError> {
        toml::from_str(source).map_err(|error| WorkspaceError::config(origin, error))
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }
}

/// The settings sources, lowest priority first.
#[derive(Debug, Clone, Default)]
pub struct SettingsLayers {
    pub user: SettingsFile,
    pub editorconfig: Option<EditorConfig>,
    pub project: SettingsFile,
}

impl SettingsLayers {
    /// Resolves in plan order: built-in default (with the language bundle),
    /// user global, user per-language, `.editorconfig`, project settings.
    pub fn resolve(&self, path: &str, language: Option<&LanguageConfig>) -> EditorSettings {
        let mut settings = EditorSettings::default();
        let name = language.map(LanguageConfig::name).unwrap_or("");

        if let Some(config) = language {
            SettingsPatch::from_language(config).apply_to(&mut settings);
        }

        self.user.editor.apply_to(&mut settings);
        apply_language_patch(&self.user, name, &mut settings);

        if let Some(editorconfig) = &self.editorconfig {
            editorconfig.patch_for(path).apply_to(&mut settings);
        }

        self.project.editor.apply_to(&mut settings);
        apply_language_patch(&self.project, name, &mut settings);
        settings
    }

    /// What the settings say about the server of `language`: the project
    /// first, then the user.
    pub fn server(&self, language: &str) -> ServerSettings {
        let [project, user] = [&self.project, &self.user].map(|file| file.servers.get(language).cloned().unwrap_or_default());
        ServerSettings {
            command: project.command.or(user.command),
            extensions: if project.extensions.is_empty() { user.extensions } else { project.extensions },
            language_id: project.language_id.or(user.language_id),
            settings: project.settings.or(user.settings),
            options: project.options.or(user.options),
        }
    }

    /// The languages that have a server in the settings.
    pub fn served_languages(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.project.servers.keys().chain(self.user.servers.keys()).map(String::as_str).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The language that the settings give files such as `path`.
    pub fn language_of(&self, path: &str) -> Option<&str> {
        let extension = crate::extension_of(path);
        let has = |server: &&ServerSettings| {
            !extension.is_empty() && server.extensions.iter().any(|own| own.trim_start_matches('.').eq_ignore_ascii_case(&extension))
        };
        [&self.project, &self.user].into_iter().find_map(|file| file.servers.iter().find(|(_, server)| has(server)).map(|(name, _)| name.as_str()))
    }

    /// The command that runs a file such as `path`.
    pub fn run_command(&self, path: &str) -> Option<&str> {
        let extension = crate::extension_of(path);
        [&self.project, &self.user].into_iter().find_map(|file| file.run.commands.get(&extension)).map(String::as_str)
    }

    /// Whether the project itself says how the file is indented.
    pub fn project_sets_indent(&self, path: &str, language: &str) -> bool {
        let sets = |patch: &SettingsPatch| patch.indent_style.is_some() || patch.indent_width.is_some();
        let editorconfig = self.editorconfig.as_ref().is_some_and(|config| sets(&config.patch_for(path)));
        editorconfig || sets(&self.project.editor) || self.project.language.get(language).is_some_and(sets)
    }
}

fn apply_language_patch(file: &SettingsFile, language: &str, settings: &mut EditorSettings) {
    if let Some(patch) = file.language.get(language) {
        patch.apply_to(settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editorconfig::parse_editorconfig;

    fn go() -> LanguageConfig {
        LanguageConfig::parse(
            "[language]\nname = \"go\"\nextensions = [\"go\"]\n[indent]\nstyle = \"tabs\"\nwidth = 4\n[editor]\ncomment_line = \"//\"\n",
            "go",
        )
        .unwrap()
    }

    #[test]
    fn language_bundle_overrides_builtin_defaults() {
        let settings = SettingsLayers::default().resolve("/w/main.go", Some(&go()));
        assert_eq!(settings.indent_style, IndentStyle::Tabs);
        assert_eq!(settings.comment_line.as_deref(), Some("//"));
        assert_eq!(settings.indent_unit(), "\t");
        assert_eq!(settings.auto_pairs.len(), 4);
    }

    #[test]
    fn resolves_layers_in_documented_order() {
        let layers = SettingsLayers {
            user: SettingsFile::parse("[editor]\nindent_width = 8\nfont_size = 16.0\n[language.go]\nindent_width = 3\n", "user").unwrap(),
            editorconfig: Some(parse_editorconfig("[*.go]\nindent_size = 2\n")),
            project: SettingsFile::parse("[editor]\nrulers = [120]\n", "project").unwrap(),
        };
        let go_settings = layers.resolve("/w/main.go", Some(&go()));
        assert_eq!(go_settings.indent_width, 2);
        assert_eq!(go_settings.font_size, 16.0);
        assert_eq!(go_settings.rulers, vec![120]);
        let plain = layers.resolve("/w/notes.txt", None);
        assert_eq!(plain.indent_width, 8);
    }

    #[test]
    fn a_language_server_is_named_by_the_project_or_the_user() {
        let user = "[servers.python]\ncommand = [\"pylsp\"]\n[servers.python.settings.pylsp]\nplugins = {}\n[servers.odin]\ncommand = [\"ols\"]\nextensions = [\".odin\"]\n[run.commands]\nodin = \"odin run {file} -file\"\n";
        let project = "[servers.python]\ncommand = []\nlanguage_id = \"py\"\n";
        let layers = SettingsLayers { user: SettingsFile::parse(user, "u").unwrap(), project: SettingsFile::parse(project, "p").unwrap(), editorconfig: None };
        let python = layers.server("python");
        assert_eq!((python.command, python.language_id.as_deref()), (Some(Vec::new()), Some("py")));
        assert!(python.settings.unwrap().contains_key("pylsp"), "what the project leaves out comes from the user");
        assert_eq!(layers.server("go"), ServerSettings::default());
        assert_eq!((layers.language_of("/w/a.ODIN"), layers.language_of("/w/a.py"), layers.language_of("/w/odin")), (Some("odin"), None, None));
        assert_eq!(layers.served_languages(), ["odin", "python"]);
        assert_eq!((layers.run_command("/w/a.odin"), layers.run_command("/w/a.rs")), (Some("odin run {file} -file"), None));
        assert_eq!(SettingsFile::parse(&layers.user.to_toml(), "again").unwrap(), layers.user);
    }

    #[test]
    fn settings_file_round_trips() {
        let mut file = SettingsFile::default();
        file.editor.indent_width = Some(2);
        let parsed = SettingsFile::parse(&file.to_toml(), "memory").unwrap();
        assert_eq!(parsed, file);
    }
}
