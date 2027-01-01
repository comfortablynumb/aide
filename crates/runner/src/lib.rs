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
mod frames;
mod golang;
mod local;
mod make_flags;
mod problems;
mod projects;
mod rerun;
mod sanitizer;
mod scripts;
mod session;
mod single;
mod test_report;
mod test_source;

pub use build_options::{BuildOptions, Variant, CHECKS, CHECK_SETTINGS};
pub use check::{check_for, check_problems, Check};
pub use cmake::{CMakeProject, OneTest};
pub use cmake_model::COMMANDS_FILE;
pub use config::{Action, RunConfig, Toolchain};
pub use coverage::{go_module_name, is_go_profile, parse_go_profile, parse_lcov, percent, Coverage, FileCoverage};
pub use coverage_run::{coverage_subject, CoverageJob};
pub use crash::{crash_place, note_place};
pub use custom::{
    append_custom, custom_entries, parse_custom, rewrite_custom, split_command, with_custom, with_layers, CustomConfig, CustomKind, CUSTOM_FILE,
    CUSTOM_TEMPLATE, SHARED_TEMPLATE,
};
pub use discover::{discover, test_config, Discovery, ProjectFiles};
pub use frames::{frame_in, Frame};
pub use local::{local_program, Surroundings, Venv};
pub use make_flags::{dry_run, write_make_commands, MAKE_FLAGS};
pub use problems::{Problem, ProblemParser, Severity};
pub use rerun::some_tests;
pub use sanitizer::own_frame;
pub use scripts::script_config;
pub use session::{start, start_as, InTerminal, Launch, OnProgram, OnTerminal, RunEvent, Session, Stream};
pub use single::{single_file_config, with_installed_compiler};
pub use test_report::{go_package, Place, TestEvent, TestOutcome, TestReader, TestResult, TestTool};
pub use test_source::TestSearch;
