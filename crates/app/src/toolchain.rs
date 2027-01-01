//! The external tools AIDE works with: which are installed, what each is
//! for, and how to get the missing ones. Installing runs the tool's own
//! installer (rustup, go) in the Terminal tool window.

use crate::ide::Ide;
use crate::servers::title_of;
use aide_lang::{known_servers, server_called, KnownServer};
use aide_process::CommandSpec;
use serde::Serialize;

/// A tool AIDE starts, and the installer command that provides it.
struct Known {
    name: &'static str,
    purpose: &'static str,
    /// Installer program and its arguments; `None` when the tool comes
    /// from the system's package manager.
    install: Option<&'static str>,
    hint: &'static str,
}

/// Installing every missing tool leaves this one out: only those who use
/// GitHub have a use for it.
const OPTIONAL: &str = "gh";
const INSTALL_GH: &str = if cfg!(windows) { "winget install -e --source winget --disable-interactivity --id GitHub.cli" } else { "brew install gh" };

/// A tool whose launcher exists without the tool itself.
const PROXIED: &str = "rust-analyzer";

const LLVM_HINT: &str = "part of LLVM: winget install LLVM.LLVM, apt install clangd lldb, or brew install llvm";

const TOOLS: [Known; 11] = [
    Known { name: "cargo", purpose: "building, running and testing Rust", install: None, hint: "install Rust from https://rustup.rs" },
    Known { name: "rust-analyzer", purpose: "Rust code insight", install: Some("rustup component add rust-analyzer"), hint: "needs rustup" },
    Known { name: "go", purpose: "building, running and testing Go", install: None, hint: "install Go from https://go.dev/dl" },
    Known {
        name: "gopls",
        purpose: "Go code insight",
        install: Some("go install golang.org/x/tools/gopls@latest"),
        hint: "needs go; add its bin folder (go env GOPATH) to PATH",
    },
    Known {
        name: "dlv",
        purpose: "debugging Go",
        install: Some("go install github.com/go-delve/delve/cmd/dlv@latest"),
        hint: "needs go; add its bin folder (go env GOPATH) to PATH",
    },
    Known { name: "clangd", purpose: "C code insight", install: None, hint: LLVM_HINT },
    Known { name: "lldb-dap", purpose: "debugging Rust and C", install: None, hint: LLVM_HINT },
    Known { name: "cmake", purpose: "building C projects", install: None, hint: "install CMake from your package manager or https://cmake.org" },
    Known { name: "git", purpose: "version control", install: None, hint: "install Git from your package manager or https://git-scm.com" },
    Known { name: "gdb", purpose: "debugging C where lldb-dap is missing", install: None, hint: "optional; install from your package manager" },
    Known { name: OPTIONAL, purpose: "checks and pull requests on GitHub", install: Some(INSTALL_GH), hint: "optional; see https://cli.github.com" },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolStatus {
    pub name: &'static str,
    pub purpose: String,
    pub installed: bool,
    /// Command that installs it, when its installer is present.
    pub install_command: Option<String>,
    pub hint: &'static str,
}

impl Ide {
    fn has_tool(&self, name: &str) -> bool {
        self.services.processes.find_program(name).is_some()
    }

    /// The command that installs the tool called `name`, when the program
    /// that does it is there.
    pub(crate) fn installer_of(&self, name: &str) -> Option<String> {
        let known = TOOLS.iter().find(|tool| tool.name == name).and_then(|tool| tool.install).map(str::to_string);
        let servers = server_called(name).map(KnownServer::installers).unwrap_or_default();
        known.into_iter().chain(servers).find(|command| command.split(' ').next().is_some_and(|program| self.has_tool(program)))
    }

    /// The server in use for each language of the open files that has no
    /// bundle, or else the one to install.
    fn server_status(&self) -> Vec<ToolStatus> {
        let mut languages: Vec<&str> = self.editors.documents().filter_map(|document| document.language.as_deref()).collect();
        languages.retain(|language| self.languages.support(language).is_none());
        languages.sort_unstable();
        languages.dedup();
        let status = |language: &str| {
            let found = self.server_spec(language).and_then(|spec| server_called(aide_workspace::file_name_of(&spec.command).split('.').next()?));
            let server = found.or_else(|| known_servers(language).next())?;
            let install_command = self.installer_of(server.program()).filter(|_| found.is_none());
            let (name, purpose) = (server.program(), format!("{} code insight", title_of(language)));
            Some(ToolStatus { name, purpose, installed: found.is_some(), install_command, hint: "see the program's own page" })
        };
        languages.into_iter().filter_map(status).collect()
    }

    /// Every tool AIDE can use, with whether it is on the search path.
    pub fn toolchain_status(&self) -> Vec<ToolStatus> {
        let processes = &self.services.processes;
        let runs = |name: &str| processes.capture(&CommandSpec::new(name).args(["--version".to_string()])).is_ok_and(|output| output.success());
        // rustup puts a `rust-analyzer` launcher on the path even when the
        // component is absent, so that one is asked for its version.
        let has = |name: &str| processes.find_program(name).is_some() && (name != PROXIED || runs(name));
        let status = |tool: &Known| ToolStatus {
            name: tool.name,
            purpose: tool.purpose.to_string(),
            installed: has(tool.name),
            install_command: self.installer_of(tool.name),
            hint: tool.hint,
        };
        TOOLS.iter().map(status).chain(self.server_status()).collect()
    }

    /// Installer commands for the missing tools, or for one named tool.
    pub fn install_commands(&self, only: Option<&str>) -> Result<Vec<String>, String> {
        let Some(name) = only else {
            let missing = self.toolchain_status().into_iter().filter(|tool| !tool.installed && tool.name != OPTIONAL);
            return Ok(missing.filter_map(|tool| tool.install_command).collect());
        };
        let hint = TOOLS.iter().find(|tool| tool.name == name).map(|tool| tool.hint);
        let hint = hint.or(server_called(name).map(|_| "no installer for it was found on this computer")).ok_or_else(|| format!("unknown tool `{name}`"))?;
        self.installer_of(name).map(|command| vec![command]).ok_or_else(|| format!("{name} cannot be installed from here: {hint}"))
    }

    /// Runs the installer commands in the Terminal tool window.
    pub fn install_tools(&mut self, only: Option<&str>) -> Result<Vec<String>, String> {
        let commands = self.install_commands(only)?;

        if commands.is_empty() {
            return Err("nothing to install: every tool with an installer is present (see Show Toolchain Status)".to_string());
        }

        self.dock.show("terminal");
        self.terminal.tabs.current = None;

        for command in &commands {
            self.terminal_run(command)?;
        }

        Ok(commands)
    }

    /// Writes the tool list into the Terminal tool window.
    pub fn show_toolchain_status(&mut self) {
        self.dock.show("terminal");
        self.terminal.tabs.current = None;
        self.terminal.push("Tools AIDE uses:".to_string());

        for tool in self.toolchain_status() {
            let state = match (tool.installed, &tool.install_command) {
                (true, _) => "installed".to_string(),
                (false, Some(command)) => format!("missing \u{2014} Install Missing Tools runs: {command}"),
                (false, None) => format!("missing \u{2014} {}", tool.hint),
            };
            self.terminal.push(format!("  {:<14} {:<40} {state}", tool.name, tool.purpose));
        }

        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    #[test]
    fn missing_tools_get_the_command_of_an_installer_that_is_present() {
        let processes = MockProcessHost::default().installed("cargo").installed("rustup").installed("gopls");
        let mut ide = Ide::new(test_services_with(MemoryFs::new(), processes));
        let status = ide.toolchain_status();
        let tool = |name: &str| status.iter().find(|tool| tool.name == name).unwrap();
        assert!(tool("cargo").installed && tool("gopls").installed && !tool("rust-analyzer").installed);
        assert_eq!(tool("rust-analyzer").install_command.as_deref(), Some("rustup component add rust-analyzer"));
        assert_eq!(tool("dlv").install_command, None, "go is not installed, so dlv cannot be fetched");
        assert_eq!(ide.install_commands(None).unwrap(), ["rustup component add rust-analyzer"]);
        assert!(ide.install_commands(Some("clangd")).unwrap_err().contains("LLVM"));
        assert!(ide.install_commands(Some("nope")).is_err());
        let proxy_only =
            MockProcessHost::default().installed("rustup").installed("rust-analyzer").on("rust-analyzer --version", MockRun::failing("Unknown binary", 1));
        let ide_with_proxy = Ide::new(test_services_with(MemoryFs::new(), proxy_only));
        assert!(!ide_with_proxy.toolchain_status()[1].installed, "the rustup launcher alone does not count");
        let real = MockProcessHost::default().installed("rust-analyzer").on("rust-analyzer --version", MockRun::ok("rust-analyzer 1.0"));
        assert!(Ide::new(test_services_with(MemoryFs::new(), real)).toolchain_status()[1].installed);
        ide.show_toolchain_status();
        assert!(ide.terminal.lines.iter().any(|line| line.contains("rust-analyzer") && line.contains("rustup component add")));
    }
}
