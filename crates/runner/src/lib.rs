//! Zero-config build and run: detects what a project can build, run and
//! test, executes it, and turns tool output into problems and test results.

mod build_options;
mod cargo;
mod check;
mod cmake;
mod cmake_model;
mod config;
mod coverage;
mod coverage_run;
mod crash;
mod custom;
mod discover;
mod failed;
mod golang;
mod make_flags;
mod problems;
mod sanitizer;
mod session;
mod single;
mod tests_parser;

pub use build_options::{BuildOptions, Variant, CHECKS, CHECK_SETTINGS};
pub use check::{check_for, check_problems, Check, Surroundings};
pub use cmake::{CMakeProject, OneTest};
pub use cmake_model::COMMANDS_FILE;
pub use config::{Action, RunConfig, Toolchain};
pub use coverage::{go_module_name, is_go_profile, parse_go_profile, parse_lcov, percent, Coverage, FileCoverage};
pub use coverage_run::{coverage_subject, CoverageJob};
pub use crash::crash_place;
pub use custom::{
    append_custom, custom_entries, parse_custom, rewrite_custom, split_command, with_custom, with_layers, CustomConfig, CustomKind, CUSTOM_FILE,
    CUSTOM_TEMPLATE, SHARED_TEMPLATE,
};
pub use discover::{discover, test_config, Discovery};
pub use failed::{failed_config, FAILED_TESTS};
pub use make_flags::{dry_run, write_make_commands, MAKE_FLAGS};
pub use problems::{Problem, ProblemParser, Severity};
pub use sanitizer::own_frame;
pub use session::{start, start_watched, OnProgram, RunEvent, Session, Stream};
pub use single::{single_file_config, with_installed_compiler};
pub use tests_parser::{TestOutcome, TestParser, TestResult};
