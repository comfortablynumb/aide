//! The coding agents AIDE knows how to start in Agent Client Protocol
//! mode, and which of them are installed on this computer.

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
}

const fn native(id: &'static str, name: &'static str, program: &'static str, args: &'static [&'static str]) -> KnownAgent {
    KnownAgent { id, name, launch: Launch::Native { program, args } }
}

/// Every agent AIDE looks for, in the order they are offered.
pub const KNOWN: [KnownAgent; 14] = [
    KnownAgent {
        id: "claude",
        name: "Claude",
        launch: Launch::Adapter { needs: "claude", adapter: "claude-agent-acp", package: "@agentclientprotocol/claude-agent-acp" },
    },
    KnownAgent { id: "codex", name: "Codex", launch: Launch::Adapter { needs: "codex", adapter: "codex-acp", package: "@agentclientprotocol/codex-acp" } },
    native("gemini", "Gemini CLI", "gemini", &["--acp"]),
    native("opencode", "OpenCode", "opencode", &["acp"]),
    native("copilot", "GitHub Copilot", "copilot", &["--acp"]),
    native("cursor", "Cursor", "cursor-agent", &["acp"]),
    native("goose", "Goose", "goose", &["acp"]),
    native("qwen", "Qwen Code", "qwen", &["--acp"]),
    native("kiro", "Kiro", "kiro-cli", &["acp"]),
    native("auggie", "Auggie", "auggie", &["--acp"]),
    native("cline", "Cline", "cline", &["--acp"]),
    native("kimi", "Kimi", "kimi", &["acp"]),
    native("vibe", "Mistral Vibe", "vibe-acp", &[]),
    native("amp", "Amp", "amp-acp", &[]),
];

/// An agent found on this computer and the command that starts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChoice {
    pub id: String,
    pub name: String,
    /// Program and arguments, as written to `[agent] command`.
    pub command: Vec<String>,
    /// How it runs, for the person choosing.
    pub note: String,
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

/// The known agents that can be started here.
pub fn detect(installed: &dyn Fn(&str) -> bool) -> Vec<AgentChoice> {
    let choice =
        |agent: &KnownAgent| agent.command(installed).map(|(command, note)| AgentChoice { id: agent.id.into(), name: agent.name.into(), command, note });
    KNOWN.iter().filter_map(choice).collect()
}

/// Names of the known agents that were not found.
pub fn missing(installed: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    KNOWN.iter().filter(|agent| agent.command(installed).is_none()).map(|agent| agent.name).collect()
}

/// The name to show for a configured command: the known agent it
/// starts, or its program.
pub fn name_of(command: &[String]) -> String {
    let program = command.first().map(|program| crate::util::program_name(program)).unwrap_or_default();
    let starts = |agent: &&KnownAgent| match agent.launch {
        Launch::Native { program: own, .. } => own == program,
        Launch::Adapter { adapter, package, .. } => adapter == program || command.iter().any(|word| word.starts_with(package)),
    };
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
    fn a_configured_command_gets_the_name_of_its_agent() {
        let command = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        assert_eq!(name_of(&command(&["npx", "-y", "@agentclientprotocol/claude-agent-acp@0.118.1"])), "Claude");
        assert_eq!(name_of(&command(&["C:/tools/opencode.cmd", "acp"])), "OpenCode");
        assert_eq!(name_of(&command(&["python", "mock-agent/agent.py"])), "python");
        assert_eq!(name_of(&[]), "");
    }
}
