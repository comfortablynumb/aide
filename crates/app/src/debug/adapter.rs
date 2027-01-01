use aide_process::{CommandSpec, ProcessHost, ADDRESS_PLACEHOLDER};
use aide_runner::Toolchain;

/// A debug adapter program speaking DAP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub command: CommandSpec,
    /// Adapter id announced in `initialize`.
    pub id: String,
    /// The adapter serves DAP on a TCP address (it has `{address}` in its
    /// arguments) instead of its standard streams.
    pub serves: bool,
}

impl Adapter {
    fn new(program: &str, args: &[String]) -> Self {
        let serves = args.iter().any(|arg| arg.contains(ADDRESS_PLACEHOLDER));
        Self { command: CommandSpec::new(program).args(args.iter().cloned()), id: program.to_string(), serves }
    }

    /// Delve at a given place, for when it is not on the search path.
    pub(crate) fn delve_at(program: &str) -> Self {
        Self { id: DELVE.to_string(), ..Self::new(program, &strings(&["dap", "--listen={address}"])) }
    }

    /// Delve debugs Go programs it builds itself, without optimizations.
    pub fn is_delve(&self) -> bool {
        self.id == DELVE
    }

    /// LLDB's adapter, also when the settings give its full path.
    pub fn is_lldb(&self) -> bool {
        ["lldb-dap", "lldb-vscode"].iter().any(|name| aide_workspace::file_name_of(&self.id.replace('\\', "/")).starts_with(name))
    }
}

const DELVE: &str = "dlv";

/// Known adapters, most preferred first: program, arguments.
const CANDIDATES: [(&str, &[&str]); 3] = [("lldb-dap", &[]), ("lldb-vscode", &[]), ("gdb", &["--interpreter=dap"])];

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

const NO_DELVE: &str = "Debugging Go needs Delve (dlv), which is not installed: with Go installed AIDE offers to install it; \
                        or run `go install github.com/go-delve/delve/cmd/dlv@latest` yourself";

/// Picks the adapter: the `[debug] adapter` setting if given; Delve for
/// Go, which the other adapters cannot debug well; otherwise the first
/// installed known adapter.
pub fn choose_adapter(custom: Option<&[String]>, toolchain: Toolchain, host: &dyn ProcessHost) -> Result<Adapter, String> {
    if let Some([program, args @ ..]) = custom {
        return Ok(Adapter::new(program, args));
    }

    if toolchain == Toolchain::Go {
        let delve = host.find_program(DELVE).map(|_| Adapter::new(DELVE, &strings(&["dap", "--listen={address}"])));
        return delve.ok_or_else(|| NO_DELVE.to_string());
    }

    for (program, args) in CANDIDATES {
        if host.find_program(program).is_some() {
            return Ok(Adapter::new(program, &strings(args)));
        }
    }

    Err("no debug adapter found: install lldb-dap (LLVM), gdb 14+ or Delve (Go), or set `adapter` under [debug] in settings.toml".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_process::MockProcessHost;

    #[test]
    fn prefers_the_setting_then_installed_adapters() {
        let host = MockProcessHost::new().installed("gdb");
        let custom = ["python".to_string(), "adapter.py".to_string()];
        assert_eq!(choose_adapter(Some(&custom), Toolchain::CMake, &host).unwrap().command.display(), "python adapter.py");
        assert_eq!(choose_adapter(None, Toolchain::CMake, &host).unwrap().command.display(), "gdb --interpreter=dap");
        assert_eq!(choose_adapter(None, Toolchain::Cargo, &host.installed("lldb-dap")).unwrap().id, "lldb-dap");
        assert!(choose_adapter(None, Toolchain::File, &MockProcessHost::new()).is_err());
    }

    #[test]
    fn go_uses_delve_when_installed() {
        let host = MockProcessHost::new().installed("lldb-dap").installed("dlv");
        let delve = choose_adapter(None, Toolchain::Go, &host).unwrap();
        assert_eq!(delve.command.display(), "dlv dap --listen={address}");
        assert!(delve.serves && delve.is_delve());
        let lldb = choose_adapter(None, Toolchain::Cargo, &host).unwrap();
        assert!(!lldb.serves && !lldb.is_delve());
        let missing = choose_adapter(None, Toolchain::Go, &MockProcessHost::new().installed("lldb-dap")).unwrap_err();
        assert!(missing.contains("Delve") && missing.contains("go install"), "{missing}");
        let custom = ["lldb-dap".to_string()];
        assert_eq!(choose_adapter(Some(&custom), Toolchain::Go, &MockProcessHost::new()).unwrap().id, "lldb-dap", "the setting still wins");
    }
}
