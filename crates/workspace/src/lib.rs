//! Workspace services: file system access, project scanning, the fuzzy file
//! index, language definitions and layered settings resolution.

mod editorconfig;
mod encoding;
mod error;
mod fileops;
mod fs;
mod fuzzy;
mod indent;
mod index;
mod language;
mod paths;
mod scan;
mod settings;
mod touched;
mod trash;
mod watch;

pub use editorconfig::{parse_editorconfig, EditorConfig};
pub use encoding::{decode, is_binary, Encoding};
pub use error::WorkspaceError;
pub use fileops::{copy_tree, free_path, free_path_unless, split_extension, FileMask};
pub use fs::{FileKind, FileStat, FileSystem, MemoryFs, RealFs};
pub use fuzzy::{fuzzy_score, FuzzyMatch};
pub use indent::{detect_indent, Indent};
pub use index::{FileIndex, FileMatch, Paths};
pub use language::{IndentStyle, LanguageConfig, LanguageRegistry};
pub use paths::{extension_of, file_name_of, glob_match, is_inside, is_markdown, normalize_path, parent_of, relative_to};
pub use scan::{is_project_marker, IgnoreScanner, ScanEntry, WorkspaceScanner, PROJECT_MARKERS};
pub use settings::{
    AgentSettings, CodeFont, DebugSettings, EditorSettings, ServerSettings, SettingsFile, SettingsLayers, SettingsPatch, SqlSettings, TerminalSettings,
};
pub use touched::{is_of_kind, Touched};
pub use trash::TRASH_NAME;
pub use watch::{Disk, FolderWatch, KnownProject, Look};
