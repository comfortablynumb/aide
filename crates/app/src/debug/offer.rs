//! Offering what debugging needs: when it cannot start for want of a
//! tool AIDE knows how to install, a popup offers to install it; the
//! installer runs in the Run tool window and debugging starts when it
//! has succeeded.

use super::adapter::Adapter;
use super::remedy::{self, Remedy, LLDB_PYTHON};
use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use aide_process::CommandSpec;
use aide_runner::{Action, RunConfig, Toolchain};
use serde::Serialize;

/// A remedy on offer, and what to debug once it is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub remedy: Remedy,
    pub config: RunConfig,
}

/// An offer as tools see it.
#[derive(Debug, Serialize)]
pub struct OfferInfo {
    pub problem: String,
    pub action: String,
    pub command: String,
    pub configuration: String,
}

impl Ide {
    fn has_program(&self, name: &str) -> bool {
        self.services.processes.find_program(name).is_some()
    }

    /// Shows `remedy` as an offer; debugging `config` follows it.
    fn offer_remedy(&mut self, remedy: Remedy, config: RunConfig) {
        self.debug.print(&format!("{}. AIDE can fix this: {} ({})", remedy.problem, remedy.label, remedy.command.display()));
        self.set_status(format!("{}: press Enter to {}", remedy.problem, lower_first(&remedy.label)));
        self.debug.offer = Some(Offer { remedy, config });
        crate::commands::open_popup(self, PopupMode::DebugOffer);
    }

    /// No adapter was found for `config`: offers its installer. False
    /// when there is nothing AIDE can install for it.
    pub(crate) fn offer_missing_adapter(&mut self, config: &RunConfig) -> bool {
        let remedy = remedy::for_missing_adapter(config.toolchain, &|name| self.has_program(name));
        remedy.map(|remedy| self.offer_remedy(remedy, config.clone())).is_some()
    }

    /// The adapter refused to launch the program: offers the Delve that
    /// fits the installed Go when that is the reason.
    pub(crate) fn offer_after_failure(&mut self, message: &str) {
        let Some(config) = self.debug.last.clone().filter(|_| message.contains("Delve")) else {
            return;
        };
        let version = self.services.processes.capture(&CommandSpec::new("dlv").args(["version".to_string()]));
        let version = version.map(|output| output.stdout).unwrap_or_default();

        if let Some(remedy) = remedy::for_delve_too_new(message, &version) {
            self.kill_debug();
            self.offer_remedy(remedy, config);
        }
    }

    /// The adapter exited without a word: offers what it lacks. False
    /// when AIDE does not know a remedy.
    pub(crate) fn offer_for_silent_adapter(&mut self, adapter: &str) -> bool {
        let has_python = self.lldb_python_folder().is_some();
        let remedy = remedy::for_silent_adapter(adapter, has_python, &|name| self.has_program(name));
        let config = self.debug.last.clone();
        remedy.zip(config).map(|(remedy, config)| self.offer_remedy(remedy, config)).is_some()
    }

    /// The folder of an installed Python 3.10 runtime, which LLDB loads.
    fn lldb_python_folder(&self) -> Option<String> {
        let local = self.services.system.env("LOCALAPPDATA");
        remedy::python_folders(local.as_deref()).into_iter().find(|folder| self.services.fs.exists(&format!("{folder}/{LLDB_PYTHON}")))
    }

    /// LLDB finds its Python runtime through the search path; a Python
    /// installed for the user alone is not on it, so it is added.
    pub(crate) fn with_lldb_python(&self, adapter: &mut Adapter) {
        let folder = self.lldb_python_folder().filter(|_| adapter.id.contains("lldb"));

        if let Some(folder) = folder {
            let path = self.services.system.env("PATH").unwrap_or_default();
            adapter.command.env.push(("PATH".to_string(), format!("{};{path}", folder.replace('/', "\\"))));
        }
    }

    /// Delve where `go install` puts it, for when that folder is not on
    /// the search path.
    pub(crate) fn delve_off_path(&self, toolchain: Toolchain) -> Option<Adapter> {
        let go_path = self.services.processes.capture(&CommandSpec::new("go").args(["env".to_string(), "GOPATH".to_string()])).ok()?;
        let folder = go_path.stdout.trim().replace('\\', "/");
        let programs = [format!("{folder}/bin/dlv.exe"), format!("{folder}/bin/dlv")];
        let found = programs.into_iter().find(|program| toolchain == Toolchain::Go && !folder.is_empty() && self.services.fs.exists(program))?;
        Some(Adapter::delve_at(&found))
    }

    /// Runs the offered installer, then debugs what was asked for.
    pub fn accept_debug_offer(&mut self) -> Result<String, String> {
        let offer = self.debug.offer.take().ok_or("nothing is on offer")?;
        let command = offer.remedy.command.display();
        let install = RunConfig::new(offer.remedy.label.clone(), Action::Build, Toolchain::Custom).step(offer.remedy.command);
        self.start_config(install);
        self.debug.pending = Some(offer.config);
        self.dock.show("run");
        Ok(command)
    }

    pub fn decline_debug_offer(&mut self) {
        if let Some(offer) = self.debug.offer.take() {
            self.set_status(format!("Not installed. To do it yourself: {}", offer.remedy.command.display()));
        }
    }

    pub fn debug_offer(&self) -> Option<OfferInfo> {
        self.debug.offer.as_ref().map(|offer| OfferInfo {
            problem: offer.remedy.problem.clone(),
            action: offer.remedy.label.clone(),
            command: offer.remedy.command.display(),
            configuration: offer.config.name.clone(),
        })
    }

    /// The rows of the offer popup: do it, or not now.
    pub(crate) fn debug_offer_items(&self) -> Vec<PopupItem> {
        let Some(offer) = &self.debug.offer else {
            return Vec::new();
        };
        let accept = format!("{}, then debug {}", offer.remedy.label, offer.config.name);
        vec![
            PopupItem { label: accept, detail: offer.remedy.command.display(), action: PopupAction::DebugOffer(true) },
            PopupItem { label: "Not now".to_string(), detail: String::new(), action: PopupAction::DebugOffer(false) },
        ]
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    const TOO_OLD: &str = "Failed to launch: Go version go1.25.4 is too old for this version of Delve (minimum supported version 1.26)";

    fn go_config() -> RunConfig {
        let mut config = RunConfig::new("go run .", Action::Run, Toolchain::Go).step(CommandSpec::new("/p/app"));
        config.program = Some("/p/app".to_string());
        config
    }

    fn ide(processes: MockProcessHost) -> Ide {
        let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/p/main.go", "package main\n"), processes));
        ide.open_folder("/p").unwrap();
        ide
    }

    #[test]
    fn missing_delve_is_offered_installed_and_debugging_follows() {
        let install = "go install github.com/go-delve/delve/cmd/dlv@latest";
        let mut ide = ide(MockProcessHost::new().installed("go").on(install, MockRun::ok("")));
        let error = ide.debug_config(go_config()).unwrap_err();
        assert!(error.contains("Delve"), "{error}");
        let offer = ide.debug_offer().unwrap();
        assert_eq!((offer.action.as_str(), offer.command.as_str()), ("Install Delve", install));
        assert_eq!(ide.popup.as_ref().map(|popup| popup.items.len()), Some(2));
        assert_eq!(ide.accept_debug_offer().unwrap(), install);
        assert!(ide.debug_offer().is_none());
        assert_eq!(ide.debug.pending.as_ref().map(|config| config.name.as_str()), Some("go run ."), "debugging waits for the installer");
    }

    #[test]
    fn without_an_installer_nothing_is_offered() {
        let mut ide = ide(MockProcessHost::new());
        assert!(ide.debug_config(go_config()).is_err());
        assert!(ide.debug_offer().is_none() && ide.popup.is_none());
        assert_eq!(ide.accept_debug_offer(), Err("nothing is on offer".to_string()));
    }

    #[test]
    fn a_delve_too_new_is_offered_the_release_that_fits() {
        let mut ide = ide(MockProcessHost::new().installed("go").on("dlv version", MockRun::ok("Delve Debugger\nVersion: 1.28.0\n")));
        ide.debug.last = Some(go_config());
        ide.offer_after_failure(TOO_OLD);
        assert_eq!(ide.debug_offer().unwrap().command, "go install github.com/go-delve/delve/cmd/dlv@v1.27.0");
        ide.decline_debug_offer();
        assert!(ide.debug_offer().is_none());
        ide.offer_after_failure("could not launch process");
        assert!(ide.debug_offer().is_none());
    }

    #[test]
    fn delve_is_found_in_the_go_folder_when_not_on_the_path() {
        let processes = MockProcessHost::new().installed("go").on("go env GOPATH", MockRun::ok("C:\\Users\\me\\go\n"));
        let fs = MemoryFs::new().with_file("C:/Users/me/go/bin/dlv.exe", "");
        let ide = Ide::new(test_services_with(fs, processes));
        let adapter = ide.delve_off_path(Toolchain::Go).unwrap();
        assert!(adapter.is_delve() && adapter.command.program == "C:/Users/me/go/bin/dlv.exe");
        assert!(ide.delve_off_path(Toolchain::Cargo).is_none());
    }
}
