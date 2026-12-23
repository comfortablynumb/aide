//! The external tools AIDE works with: which are installed, what each is
//! for, and how to get the missing ones. Installing runs the tool's own
//! installer (rustup, go) in the Terminal tool window.

use crate::ide::Ide;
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

/// A tool whose launcher exists without the tool itself.
const PROXIED: &str = "rust-analyzer";

const LLVM_HINT: &str = "part of LLVM: winget install LLVM.LLVM, apt install clangd lldb, or brew install llvm";

const TOOLS: [Known; 10] = [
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
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolStatus {
    pub name: &'static str,
    pub purpose: &'static str,
    pub installed: bool,
    /// Command that installs it, when its installer is present.
    pub install_command: Option<&'static str>,
    pub hint: &'static str,
}

impl Ide {
    /// Every tool AIDE can use, with whether it is on the search path.
    pub fn toolchain_status(&self) -> Vec<ToolStatus> {
        let processes = &self.services.processes;
        let runs = |name: &str| processes.capture(&CommandSpec::new(name).args(["--version".to_string()])).is_ok_and(|output| output.success());
        // rustup puts a `rust-analyzer` launcher on the path even when the
        // component is absent, so that one is asked for its version.
        let has = |name: &str| processes.find_program(name).is_some() && (name != PROXIED || runs(name));
        let runnable = |command: &&'static str| command.split(' ').next().is_some_and(has);
        let status = |tool: &Known| ToolStatus {
            name: tool.name,
            purpose: tool.purpose,
            installed: has(tool.name),
            install_command: tool.install.filter(runnable),
            hint: tool.hint,
        };
        TOOLS.iter().map(status).collect()
    }

    /// Installer commands for the missing tools, or for one named tool.
    pub fn install_commands(&self, only: Option<&str>) -> Result<Vec<&'static str>, String> {
        let status = self.toolchain_status();

        if let Some(name) = only {
            let tool = status.iter().find(|tool| tool.name == name).ok_or_else(|| format!("unknown tool `{name}`"))?;
            return tool.install_command.map(|command| vec![command]).ok_or_else(|| format!("{name} cannot be installed from here: {}", tool.hint));
        }

        Ok(status.iter().filter(|tool| !tool.installed).filter_map(|tool| tool.install_command).collect())
    }

    /// Runs the installer commands in the Terminal tool window.
    pub fn install_tools(&mut self, only: Option<&str>) -> Result<Vec<&'static str>, String> {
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
            let state = match (tool.installed, tool.install_command) {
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
        assert_eq!(tool("rust-analyzer").install_command, Some("rustup component add rust-analyzer"));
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
