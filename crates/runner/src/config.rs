use aide_process::CommandSpec;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Build,
    Run,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Toolchain {
    Cargo,
    Go,
    CMake,
    Make,
    /// A single source file compiled directly.
    File,
    /// A command of any other language: an interpreter, or the tool of
    /// its projects.
    Script,
    /// Written by the user in `.aide/run.toml`.
    Custom,
}

/// Something the user can start: a named sequence of commands. Later
/// commands run only when the earlier ones succeeded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunConfig {
    pub name: String,
    pub action: Action,
    pub toolchain: Toolchain,
    pub steps: Vec<CommandSpec>,
    /// For run configurations: steps that only build, and the program they
    /// produce. This is what the debugger launches.
    pub program: Option<String>,
    /// Entry source file (Cargo, CMake) or package directory (Go) of a run
    /// configuration; maps gutter run markers to configurations.
    pub source: Option<String>,
    /// The language it is listed under when its toolchain does not tell.
    pub language: Option<&'static str>,
    /// It runs these tests of the last run again: their places in the
    /// list of its results.
    #[serde(skip)]
    pub again: Option<Vec<usize>>,
}

impl RunConfig {
    pub fn new(name: impl Into<String>, action: Action, toolchain: Toolchain) -> Self {
        Self { name: name.into(), action, toolchain, steps: Vec::new(), program: None, source: None, language: None, again: None }
    }

    pub fn step(mut self, step: CommandSpec) -> Self {
        self.steps.push(step);
        self
    }
}
