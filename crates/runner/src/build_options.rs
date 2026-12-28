//! How C and C++ projects are built: the build type or CMake preset, and
//! whether the program checks itself for memory errors.

use serde::{Deserialize, Serialize};

/// The compiler options that make a program check itself.
/// Microsoft's C++ library would need a library of its own for them that
/// clang does not find.
pub const CHECKS: [&str; 2] =
    if cfg!(windows) { ["-fsanitize=address", "-D_DISABLE_STL_ANNOTATION"] } else { ["-fsanitize=address,undefined", "-fno-omit-frame-pointer"] };

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Variant {
    #[default]
    Debug,
    Release,
    RelWithDebInfo,
    MinSizeRel,
    /// A configure preset of `CMakePresets.json`.
    Preset(String),
}

impl Variant {
    pub const TYPES: [Variant; 4] = [Variant::Debug, Variant::Release, Variant::RelWithDebInfo, Variant::MinSizeRel];

    /// The name CMake has for it.
    pub fn name(&self) -> &str {
        match self {
            Variant::Debug => "Debug",
            Variant::Release => "Release",
            Variant::RelWithDebInfo => "RelWithDebInfo",
            Variant::MinSizeRel => "MinSizeRel",
            Variant::Preset(name) => name,
        }
    }

    /// The build type or, for any other name, the preset called so.
    pub fn from_name(name: &str) -> Self {
        Self::TYPES.into_iter().find(|kind| kind.name().eq_ignore_ascii_case(name)).unwrap_or_else(|| Variant::Preset(name.to_string()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildOptions {
    pub variant: Variant,
    /// Build with the address sanitizer (and more where there is more).
    pub sanitize: bool,
    /// The search path for programs, which a checked program needs more
    /// folders in on Windows.
    pub path: String,
    /// Settings of the checks, for the environment of the program.
    pub checks: Vec<(String, String)>,
}

/// What the checks are told, by the name of the variable: to say where a
/// thing happened, and to leave out the key to the bytes around it.
pub const CHECK_SETTINGS: [(&str, &str); 2] = [("ASAN_OPTIONS", "print_legend=0"), ("UBSAN_OPTIONS", "print_stacktrace=1")];

impl BuildOptions {
    /// The build tree, relative to the project. Every variant has its own,
    /// so that going back and forth does not build everything again.
    pub fn folder(&self) -> String {
        let safe = |name: &str| name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect::<String>();
        let variant = match &self.variant {
            Variant::Debug => String::new(),
            Variant::Preset(name) => format!("-preset-{}", safe(name)),
            other => format!("-{}", other.name().to_lowercase()),
        };
        format!("build/aide{variant}{}", if self.sanitize { "-checked" } else { "" })
    }

    /// The build type, unless a preset decides it.
    pub(crate) fn build_type(&self) -> Option<&str> {
        (!matches!(self.variant, Variant::Preset(_))).then(|| self.variant.name())
    }

    /// `Debug`, `Release, checked` ... for people.
    pub fn label(&self) -> String {
        format!("{}{}", self.variant.name(), if self.sanitize { ", checked" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_has_a_build_tree_of_its_own() {
        let folder = |name: &str, sanitize| BuildOptions { variant: Variant::from_name(name), sanitize, ..Default::default() }.folder();
        assert_eq!(folder("debug", false), "build/aide");
        assert_eq!(folder("Release", true), "build/aide-release-checked");
        assert_eq!(folder("ci/linux", false), "build/aide-preset-ci-linux");
        assert_eq!(BuildOptions { variant: Variant::Release, sanitize: true, ..Default::default() }.label(), "Release, checked");
    }
}
