//! The coding agents AIDE knows how to start, in Agent Client Protocol
//! mode or as their own program in a terminal, and which of them are
//! installed on this computer.

/// How an agent is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Launch {
    /// The agent's own program speaks the protocol with these arguments.
    Native { program: &'static str, args: &'static [&'static str] },
    /// The agent's program (`needs`) does not speak the protocol itself:
    /// an adapter does, either installed as `adapter` or run through
    /// `npx` from the npm package.
    Adapter { needs: &'static str, adapter: &'static str, package: &'static str },
}

/// An agent AIDE can look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownAgent {
    pub id: &'static str,
    pub name: &'static str,
    launch: Launch,
    /// The program whose own interface runs in a terminal, if it has one.
    cli: Option<&'static str>,
    /// Arguments with which that program answers the question on its
    /// standard input once, without tools that change anything.
    once: Option<&'static [&'static str]>,
}

const fn native(id: &'static str, name: &'static str, program: &'static str, args: &'static [&'static str]) -> KnownAgent {
    KnownAgent { id, name, launch: Launch::Native { program, args }, cli: None, once: None }
}

const fn adapted(id: &'static str, name: &'static str, needs: &'static str, adapter: (&'static str, &'static str)) -> KnownAgent {
    KnownAgent { id, name, launch: Launch::Adapter { needs, adapter: adapter.0, package: adapter.1 }, cli: Some(needs), once: None }
}

impl KnownAgent {
    /// The agent's own interface is started with `program`.
    const fn cli(mut self, program: &'static str) -> Self {
        self.cli = Some(program);
        self
    }

    const fn once(mut self, args: &'static [&'static str]) -> Self {
        self.once = Some(args);
        self
    }
}

/// Every agent AIDE looks for, in the order they are offered.
pub const KNOWN: [KnownAgent; 14] = [
    adapted("claude", "Claude", "claude", ("claude-agent-acp", "@agentclientprotocol/claude-agent-acp")).once(&[
        "-p",
        "--tools",
        "",
        "--no-session-persistence",
    ]),
    adapted("codex", "Codex", "codex", ("codex-acp", "@agentclientprotocol/codex-acp")).once(&[
        "exec",
        "--sandbox",
        "read-only",
        "--skip-git-repo-check",
        "--ephemeral",
        "--color",
        "never",
        "-",
    ]),
    native("gemini", "Gemini CLI", "gemini", &["--acp"]).cli("gemini"),
    native("opencode", "OpenCode", "opencode", &["acp"]).cli("opencode"),
    native("copilot", "GitHub Copilot", "copilot", &["--acp"]).cli("copilot"),
    native("cursor", "Cursor", "cursor-agent", &["acp"]).cli("cursor-agent"),
    native("goose", "Goose", "goose", &["acp"]),
    native("qwen", "Qwen Code", "qwen", &["--acp"]).cli("qwen"),
    native("kiro", "Kiro", "kiro-cli", &["acp"]),
    native("auggie", "Auggie", "auggie", &["--acp"]).cli("auggie"),
    native("cline", "Cline", "cline", &["--acp"]),
    native("kimi", "Kimi", "kimi", &["acp"]),
    native("vibe", "Mistral Vibe", "vibe-acp", &[]).cli("vibe"),
    native("amp", "Amp", "amp-acp", &[]).cli("amp"),
];

/// A command that starts an agent, and how it is talked to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentRun {
    /// Program and arguments.
    pub command: Vec<String>,
    /// The program's own interface runs in a terminal in the Agent tab;
    /// false when it speaks the Agent Client Protocol.
    pub terminal: bool,
}

/// An agent found on this computer and the command that starts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChoice {
    pub id: String,
    pub name: String,
    /// Program and arguments, as written to `[agent] command`.
    pub command: Vec<String>,
    /// How it runs, for the person choosing.
    pub note: String,
    /// Its own interface runs in a terminal.
    pub terminal: bool,
}

impl AgentChoice {
    pub fn run(&self) -> AgentRun {
        AgentRun { command: self.command.clone(), terminal: self.terminal }
    }

    /// The name with the way it runs, as lists show it.
    pub fn title(&self) -> String {
        format!("{} \u{2014} {}", self.name, if self.terminal { "terminal" } else { "ACP" })
    }
}

impl KnownAgent {
    /// The command that starts the agent, if what it needs is installed.
    /// `installed` tells whether a program is on the `PATH`.
    fn command(&self, installed: &dyn Fn(&str) -> bool) -> Option<(Vec<String>, String)> {
        let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();

        match self.launch {
            Launch::Native { program, args } => installed(program).then(|| {
                (
                    std::iter::once(program).chain(args.iter().copied()).map(str::to_string).collect(),
                    format!("runs {program} {}", args.join(" ")).trim_end().to_string(),
                )
            }),
            Launch::Adapter { adapter, .. } if installed(adapter) => Some((words(&[adapter]), format!("through {adapter}"))),
            Launch::Adapter { needs, package, .. } if installed(needs) && installed("npx") => {
                Some((words(&["npx", "-y", package]), format!("through npx, which downloads {package} the first time")))
            }
            Launch::Adapter { .. } => None,
        }
    }
}

/// The known agents that can be started here in protocol mode.
pub fn detect(installed: &dyn Fn(&str) -> bool) -> Vec<AgentChoice> {
    let choice = |agent: &KnownAgent| {
        agent.command(installed).map(|(command, note)| AgentChoice { id: agent.id.into(), name: agent.name.into(), command, note, terminal: false })
    };
    KNOWN.iter().filter_map(choice).collect()
}

/// The known agents whose own program is installed and can run in a
/// terminal. Their ids end in `-terminal`.
pub fn detect_terminal(installed: &dyn Fn(&str) -> bool) -> Vec<AgentChoice> {
    let choice = |agent: &KnownAgent| {
        agent.cli.filter(|cli| installed(cli)).map(|cli| AgentChoice {
            id: format!("{}-terminal", agent.id),
            name: agent.name.into(),
            command: vec![cli.to_string()],
            note: format!("runs {cli} itself, with all its commands and options"),
            terminal: true,
        })
    };
    KNOWN.iter().filter_map(choice).collect()
}

/// The command that answers one question: with the agent called
/// `preferred`, else with the first installed one that can.
pub fn answering(preferred: &str, installed: &dyn Fn(&str) -> bool) -> Option<Vec<String>> {
    let command = |agent: &KnownAgent| {
        let (cli, args) = agent.cli.filter(|cli| installed(cli)).zip(agent.once)?;
        Some(std::iter::once(cli).chain(args.iter().copied()).map(str::to_string).collect())
    };
    KNOWN.iter().find(|agent| agent.name == preferred).and_then(command).or_else(|| KNOWN.iter().find_map(command))
}

/// Names of the known agents that were not found.
pub fn missing(installed: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    KNOWN.iter().filter(|agent| agent.command(installed).is_none()).map(|agent| agent.name).collect()
}

/// The name to show for a configured command: the known agent it
/// starts, or its program.
pub fn name_of(command: &[String]) -> String {
    let program = command.first().map(|program| crate::util::program_name(program)).unwrap_or_default();
    let speaks = |agent: &KnownAgent| match agent.launch {
        Launch::Native { program: own, .. } => own == program,
        Launch::Adapter { adapter, package, .. } => adapter == program || command.iter().any(|word| word.starts_with(package)),
    };
    let starts = |agent: &&KnownAgent| speaks(agent) || agent.cli == Some(program.as_str());
    KNOWN.iter().find(starts).map_or(program, |agent| agent.name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(programs: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |name| programs.contains(&name)
    }

    #[test]
    fn agents_with_their_own_protocol_mode_are_offered_as_they_are() {
        let choices = detect(&found(&["opencode", "gemini", "node"]));
        let commands: Vec<String> = choices.iter().map(|choice| choice.command.join(" ")).collect();
        assert_eq!(commands, ["gemini --acp", "opencode acp"]);
        assert_eq!((choices[1].id.as_str(), choices[1].name.as_str()), ("opencode", "OpenCode"));
    }

    #[test]
    fn claude_and_codex_run_through_their_adapter() {
        let with_npx = detect(&found(&["claude", "codex", "npx"]));
        assert_eq!(with_npx[0].command, ["npx", "-y", "@agentclientprotocol/claude-agent-acp"]);
        assert_eq!(with_npx[1].command, ["npx", "-y", "@agentclientprotocol/codex-acp"]);
        assert!(with_npx[0].note.contains("downloads"));
        assert_eq!(detect(&found(&["claude", "claude-agent-acp", "npx"]))[0].command, ["claude-agent-acp"], "an installed adapter is preferred");
        assert!(detect(&found(&["claude"])).is_empty(), "without npx or the adapter Claude cannot be started");
        assert!(missing(&found(&["claude"])).contains(&"Claude"));
    }

    #[test]
    fn agents_with_an_interface_of_their_own_are_offered_in_a_terminal() {
        let choices = detect_terminal(&found(&["claude", "codex", "goose", "vibe-acp"]));
        let ids: Vec<&str> = choices.iter().map(|choice| choice.id.as_str()).collect();
        assert_eq!(ids, ["claude-terminal", "codex-terminal"], "no adapter is needed, and Goose is only known in protocol mode");
        assert_eq!((choices[0].command.join(" ").as_str(), choices[0].terminal, choices[0].title().as_str()), ("claude", true, "Claude \u{2014} terminal"));
        let command = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        assert_eq!((name_of(&command(&["claude", "--model", "x"])), name_of(&command(&["C:/bin/codex.exe"]))), ("Claude".to_string(), "Codex".to_string()));
    }

    #[test]
    fn a_question_goes_to_the_agent_in_use_or_to_one_that_can_answer() {
        let program = |preferred: &str, found: &dyn Fn(&str) -> bool| answering(preferred, found).map(|command| command[..2].join(" "));
        let both = found(&["claude", "codex"]);
        assert_eq!(program("Codex", &both).as_deref(), Some("codex exec"));
        assert_eq!(program("Goose", &both).as_deref(), Some("claude -p"));
        assert_eq!(program("Claude", &found(&["codex", "goose"])).as_deref(), Some("codex exec"));
        assert_eq!(program("Goose", &found(&["goose"])), None);
    }

    #[test]
    fn a_configured_command_gets_the_name_of_its_agent() {
        let command = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        assert_eq!(name_of(&command(&["npx", "-y", "@agentclientprotocol/claude-agent-acp@0.118.1"])), "Claude");
        assert_eq!(name_of(&command(&["C:/tools/opencode.cmd", "acp"])), "OpenCode");
        assert_eq!(name_of(&command(&["python", "mock-agent/agent.py"])), "python");
        assert_eq!(name_of(&[]), "");
    }
}
