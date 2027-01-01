//! Debugging a program that runs already: choosing it from the list of
//! processes, and the adapter that fits it.

use super::{choose_adapter, Debuggee, Exceptions};
use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use crate::processes::ProcessInfo;
use aide_dap::LaunchSpec;
use aide_runner::Toolchain;

impl Ide {
    /// The running programs, without AIDE itself, newest first.
    pub fn attachable(&self) -> Vec<ProcessInfo> {
        let own = self.services.system.pid();
        let mut processes = self.services.system.processes();
        processes.retain(|process| process.pid != own);
        processes.sort_by_key(|process| (!self.is_ours(process), std::cmp::Reverse(process.pid)));
        processes
    }

    /// Whether the program was built from the open project.
    fn is_ours(&self, process: &ProcessInfo) -> bool {
        self.workspace.as_ref().is_some_and(|workspace| process.path.starts_with(&format!("{}/", workspace.root)))
    }

    /// Opens the list of running programs to attach to.
    pub fn choose_process(&mut self) {
        self.debug.processes = self.attachable();
        crate::commands::open_popup(self, PopupMode::Attach);
    }

    pub(crate) fn process_items(&self, query: &str) -> Vec<PopupItem> {
        let wanted = query.to_lowercase();
        let matches = |process: &&ProcessInfo| process.name.to_lowercase().contains(&wanted) || process.pid.to_string().starts_with(&wanted);
        let item = |process: &ProcessInfo| PopupItem {
            label: format!("{}  {}", process.name, process.pid),
            detail: process.path.clone(),
            action: PopupAction::Attach(process.pid),
        };
        self.debug.processes.iter().filter(matches).map(item).collect()
    }

    /// What `process` was written in, as far as the project tells: Delve
    /// is for Go programs, the other adapters for the rest.
    fn toolchain_of(&self, process: &ProcessInfo) -> Toolchain {
        let configs = &self.run.configs;
        let built = configs.iter().find(|config| config.program.as_deref() == Some(process.path.as_str()));
        built.or(configs.first()).map_or(Toolchain::File, |config| config.toolchain)
    }

    /// Starts debugging the running program `pid`.
    pub fn attach_to(&mut self, pid: u32) -> Result<(), String> {
        let process = self.attachable().into_iter().find(|process| process.pid == pid).ok_or_else(|| format!("no program with the id {pid} is running"))?;
        let toolchain = self.toolchain_of(&process);
        let custom = self.debug_adapter_setting();
        let adapter = choose_adapter(custom.as_deref(), toolchain, self.services.processes.as_ref());
        let mut adapter = adapter.or_else(|error| self.delve_off_path(toolchain).ok_or(error))?;
        self.with_lldb_python(&mut adapter);
        self.kill_debug();
        self.debug.last = None;
        let mode = adapter.is_delve().then(|| "local".to_string());
        let launch =
            LaunchSpec { adapter_id: adapter.id.clone(), attach: Some(pid), mode, init_commands: super::init_commands(&adapter), ..Default::default() };
        self.start_session(adapter, launch, Debuggee { name: format!("{} ({pid})", process.name), way: None })
    }

    /// Goes to the next choice of when exceptions stop the program.
    pub(crate) fn step_exceptions(&mut self, forward: bool) -> Result<(), String> {
        self.set_exceptions(crate::prefs::cycle(&Exceptions::ALL, self.exceptions(), forward))
    }
}

#[cfg(test)]
mod tests {
    use crate::ide::Ide;
    use crate::processes::ProcessInfo;
    use crate::services::{test_services_with, TestSystem};
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide() -> Ide {
        let process = |pid, path: &str| ProcessInfo { pid, name: aide_workspace::file_name_of(path).into(), path: path.into() };
        let mut services = test_services_with(
            MemoryFs::new().with_file("/w/main.c", "int main() { return 0; }\n"),
            MockProcessHost::new().installed("lldb-dap").on("lldb-dap", MockRun::ok("")),
        );
        let processes = vec![process(1, "/bin/aide"), process(5, "/w/build/app"), process(40, "/bin/other"), process(41, "/bin/shell")];
        services.system = Arc::new(TestSystem { processes, ..Default::default() });
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide
    }

    #[test]
    fn the_programs_of_the_project_come_first_and_aide_is_left_out() {
        let mut ide = ide();
        ide.choose_process();
        let labels = |ide: &Ide, query: &str| ide.process_items(query).into_iter().map(|item| item.label).collect::<Vec<_>>();
        assert_eq!(labels(&ide, ""), ["app  5", "shell  41", "other  40"]);
        assert_eq!(labels(&ide, "4"), ["shell  41", "other  40"]);
        assert_eq!(labels(&ide, "OTH"), ["other  40"]);
    }

    #[test]
    fn attaching_starts_a_session_for_the_process() {
        let mut ide = ide();
        assert!(ide.attach_to(1).is_err() && ide.attach_to(99).is_err());
        ide.attach_to(5).unwrap();
        assert_eq!((ide.debug.phase(), ide.debug.name()), ("starting", Some("app (5)")));
        assert!(ide.rerun_debug().is_err(), "there is nothing to start again");
    }
}
