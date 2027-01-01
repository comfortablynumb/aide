//! Whether the programs of the open folder may run. AIDE starts nothing
//! from a folder it has not seen before until the user trusts it: a
//! language server alone runs the build scripts of a Rust project, and
//! Git runs what the configuration of a repository names. The files can
//! be read and edited meanwhile.
//!
//! The gate in front of the process host keeps the promise; what starts
//! by itself asks [`Ide::is_trusted`] first. A program that is refused
//! was wanted by the user, so the question is asked again.

use crate::form::{Field, Form, FormButton, FormEvent, FormKind};
use crate::ide::Ide;
use crate::projects::read_recent;
use aide_tools::Level;
use aide_workspace::{is_inside, parent_of, FileSystem};
use serde_json::Value;

const FILE: &str = "trusted.json";
/// How long after a command a refused program is put down to it.
const RECENT_MS: u64 = 2000;
/// Commands that need the run configurations, which are looked for first.
const CONFIGURED: [&str; 5] = ["run.", "build.", "test.", "debug.", "profile."];

/// What the bar over the editor says.
pub(crate) const NOTICE: &str = "You have not trusted this folder yet. AIDE starts nothing from it: no completion, no Git, no Run.";

/// A command that runs programs, and when it was given.
#[derive(Debug, Clone, PartialEq)]
struct Given {
    name: String,
    arguments: Value,
    at_ms: u64,
}

#[derive(Debug, Default)]
pub struct Trust {
    /// The open folder, while it is not trusted.
    pub(crate) untrusted: Option<String>,
    /// The question waits for the window.
    unasked: bool,
    last: Option<Given>,
    /// What is done once the folder is trusted.
    then: Option<Given>,
    /// The highest level of tools, while an agent uses one.
    pub(crate) cap: Option<Level>,
}

/// The folders the user trusts. Before there was such a list every
/// project was: the recent ones are taken over.
fn read_trusted(fs: &dyn FileSystem, user_dir: Option<&str>) -> Vec<String> {
    let stored = user_dir.and_then(|dir| fs.read_to_string(&format!("{dir}/{FILE}")).ok());
    stored.map_or_else(|| read_recent(fs, user_dir), |text| serde_json::from_str(&text).unwrap_or_default())
}

/// The folder around a project, unless that is a whole drive.
fn around(folder: &str) -> Option<&str> {
    parent_of(folder).filter(|parent| parent.contains('/'))
}

impl Ide {
    /// Whether programs may be started.
    pub fn is_trusted(&self) -> bool {
        self.services.gate.is_open()
    }

    pub fn trusted_folders(&self) -> Vec<String> {
        read_trusted(self.services.fs.as_ref(), self.services.user_dir.as_deref())
    }

    fn write_trusted(&self, folders: &[String]) {
        if let Some(dir) = &self.services.user_dir {
            let json = serde_json::to_string_pretty(folders).unwrap_or_default();
            let fs = &self.services.fs;
            // Without the list the question is asked again next time.
            let _ = fs.create_dir_all(dir).and_then(|()| fs.write(&format!("{dir}/{FILE}"), json.as_bytes()));
        }
    }

    /// Decides about the folder that is being opened, before anything of
    /// it is started. A folder without files has nothing to fear.
    pub(crate) fn review_trust(&mut self, folder: &str) {
        let folders = self.trusted_folders();
        // Written at once: the folder joins the recent projects.
        self.write_trusted(&folders);
        let is_empty = self.services.fs.read_dir(folder).is_ok_and(|names| names.is_empty());
        self.services.gate.set_open(is_empty || folders.iter().any(|trusted| is_inside(folder, trusted)));
        self.os.trust.untrusted = (!self.is_trusted()).then(|| folder.to_string());
        self.os.trust.unasked = !self.is_trusted();
    }

    /// The same for a file that is opened without a folder, when a
    /// language server would be started for it. Returns whether it may.
    pub(crate) fn may_serve(&mut self, path: &str) -> bool {
        let folder = parent_of(path).filter(|_| self.workspace.is_none()).unwrap_or_default();

        if !folder.is_empty() && !self.trusted_folders().iter().any(|trusted| is_inside(folder, trusted)) {
            self.services.gate.set_open(false);
            self.os.trust.untrusted = (!self.is_trusted()).then(|| folder.to_string());
            self.request_redraw();
        }

        self.is_trusted()
    }

    /// Whether a command may run now: while an agent uses a tool that
    /// presses keys or buttons, nothing above its level does.
    pub(crate) fn agent_may(&self, name: &str) -> bool {
        self.os.trust.cap.is_none_or(|cap| self.registry().get(name).is_none_or(|info| info.level <= cap))
    }

    /// Remembers a command that runs programs, in case it needs trust.
    pub(crate) fn note_command(&mut self, name: &str, arguments: &Value) {
        if !self.is_trusted() && self.registry().get(name).is_some_and(|info| info.level >= Level::Execute) {
            self.os.trust.last = Some(Given { name: name.to_string(), arguments: arguments.clone(), at_ms: self.services.clock.now_ms() });
        }
    }

    /// What to say when there is no run configuration for something. In a
    /// folder that is not trusted none was looked for: `why` is not the
    /// reason, and the question is asked.
    pub(crate) fn no_config(&self, why: impl Into<String>) -> String {
        if self.is_trusted() {
            return why.into();
        }

        self.services.gate.refuse();
        "this folder is not trusted yet".to_string()
    }

    /// Asks when a folder was opened that is not trusted, and when the
    /// user wanted to run something in it. Without a window nobody is
    /// there to ask.
    pub(crate) fn trust_tick(&mut self) {
        let refused = self.services.gate.take_refused();

        if self.os.trust.untrusted.is_none() || !self.modals.detached || self.modals.form.is_some() || !(refused || self.os.trust.unasked) {
            return;
        }

        let since = self.services.clock.now_ms().saturating_sub(RECENT_MS);
        self.os.trust.then = self.os.trust.last.take().filter(|given| refused && given.at_ms >= since);
        self.ask_trust();
    }

    /// Shows the question.
    pub fn ask_trust(&mut self) {
        self.os.trust.unasked = false;
        let Some(folder) = self.os.trust.untrusted.clone() else {
            return self.set_status("This folder is trusted");
        };
        let mut form = Form::new(FormKind::Trust, "Do You Trust This Folder?");
        let mut fields = vec![
            Field::line(&folder),
            Field::line("A project can bring programs along that run without being asked for, such as"),
            Field::line("the build scripts a language server starts. Trust it if you know where it is from."),
        ];
        fields
            .extend(around(&folder).map(|parent| Field::check("all", "Trust its parent folder", &format!("Also everything else in {parent}, now and later"))));
        form.set_fields(fields);
        form.note = "Without trust you can read and edit the files, and nothing is started.".to_string();
        form.buttons = vec![FormButton { key: "cancel", label: "Not Now", primary: false }, FormButton { key: "trust", label: "Trust Folder", primary: true }];
        self.show_form(form);
    }

    pub(crate) fn trust_form_event(&mut self, event: FormEvent) {
        let FormEvent::Button(button) = event else {
            return;
        };
        let Some(mut form) = self.modals.form.take().filter(|_| button == "trust") else {
            return;
        };
        let folder = self.os.trust.untrusted.clone().unwrap_or_default();
        let whole = around(&folder).filter(|_| form.value("all") == "true").unwrap_or(&folder);

        if let Err(error) = self.trust_folder(whole) {
            form.error = error;
            self.modals.form = Some(form);
        }
    }

    /// Trusts `folder` with everything in it, and starts what waited for
    /// that. Agents cannot do it, unless they may change the system.
    pub fn trust_folder(&mut self, folder: &str) -> Result<(), String> {
        if self.os.trust.cap.is_some_and(|cap| cap < Level::System) {
            return Err("only the user can trust a folder, in the window of AIDE".to_string());
        }

        let mut folders = self.trusted_folders();
        folders.retain(|trusted| !is_inside(trusted, folder));
        folders.push(folder.to_string());
        self.write_trusted(&folders);
        self.services.gate.set_open(true);
        self.os.trust.untrusted = None;
        self.set_status(format!("{folder} is trusted"));
        self.wake_project();
        Ok(())
    }

    /// Trusts a folder that was made out of the open one, such as the
    /// worktree of an agent, when that one is trusted for good.
    pub(crate) fn trust_copy(&self, folder: &str) {
        let mut folders = self.trusted_folders();
        let covers = |path: &str| folders.iter().any(|trusted| is_inside(path, trusted));

        if self.workspace.as_ref().is_some_and(|workspace| covers(&workspace.root)) && !covers(folder) {
            folders.push(folder.to_string());
            self.write_trusted(&folders);
        }
    }

    /// Starts what was left out while the folder was not trusted.
    fn wake_project(&mut self) {
        self.load_plugins();

        for index in self.editors.document_tabs() {
            self.lsp_open(index);
        }

        self.vcs_refresh();
        self.discover_run_configs();
        self.go_on(self.workspace.is_none());
        self.request_redraw();
    }

    /// Does what the user wanted when the question was asked. `found`
    /// tells that the run configurations were looked for.
    pub(crate) fn go_on(&mut self, found: bool) {
        let ready = |given: &mut Given| found || !CONFIGURED.iter().any(|prefix| given.name.starts_with(prefix));

        if let Some(given) = self.os.trust.then.take_if(ready) {
            let done = self.run_command(&given.name, given.arguments).map(|_| ()).map_err(|error| error.to_string());
            self.status_of(done);
        }
    }

    /// Takes the trust back. What the user started goes on.
    pub fn distrust_folder(&mut self) -> Result<(), String> {
        let folder = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;
        let (gone, kept): (Vec<String>, Vec<String>) = self.trusted_folders().into_iter().partition(|trusted| is_inside(&folder, trusted));
        self.write_trusted(&kept);
        self.services.gate.set_open(false);

        if self.is_trusted() {
            return Err("AIDE was started with --trust: the folder is asked about the next time".to_string());
        }

        self.lsp.stop_all();
        self.lsp.diagnostics.clear();
        self.clear_server_views();
        self.os.trust.untrusted = Some(folder);
        self.set_status(format!("No longer trusted: {}", gone.join(", ")));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::tests::until;
    use crate::services::{test_services, Services};
    use aide_process::{Gate, GatedHost, MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    const PROJECT: &str = "/home/me/code/app";

    fn files() -> MemoryFs {
        let source = "package main\n\nfunc main() {}\n";
        let app = MemoryFs::new().with_file("/home/me/code/app/main.go", source).with_file("/home/me/code/app/go.mod", "module app\n");
        app.with_file("/home/me/code/other/main.go", source)
    }

    /// Services that start programs only in folders that are trusted.
    fn guarded(fs: MemoryFs) -> (Services, Arc<MockProcessHost>) {
        let host = Arc::new(MockProcessHost::new().installed("git").installed("gopls").installed("go").on("git", MockRun::ok("")).on("go", MockRun::ok("")));
        let gate = Arc::new(Gate::default());
        let services = Services { processes: Arc::new(GatedHost::new(host.clone(), gate.clone())), gate, ..test_services(fs) };
        (services, host)
    }

    fn opened(fs: MemoryFs) -> (Ide, Arc<MockProcessHost>) {
        let (services, host) = guarded(fs);
        let mut ide = Ide::new(services);
        ide.modals.detached = true;
        ide.open_folder(PROJECT).unwrap();
        ide.open_file("/home/me/code/app/main.go").unwrap();
        ide.tick();
        (ide, host)
    }

    fn press(ide: &mut Ide, label: &str) -> Result<(), String> {
        let key = ide.modals.form.as_ref().and_then(|form| form.buttons.iter().find(|button| button.label == label)).unwrap().key;
        ide.drive_form(|_| Ok(FormEvent::Button(key)))
    }

    /// The programs started, without the one that looks for updates.
    fn programs(host: &MockProcessHost) -> Vec<String> {
        host.displayed_runs().iter().filter_map(|run| run.split(' ').next().map(str::to_string)).filter(|program| program != "curl").collect()
    }

    #[test]
    fn nothing_starts_in_an_unknown_folder_until_it_is_trusted() {
        let (mut ide, host) = opened(files());
        assert!(programs(&host).is_empty(), "{:?}", programs(&host));
        let form = ide.modals.form.as_ref().unwrap();
        assert_eq!((form.kind, form.fields[0].label.as_str()), (FormKind::Trust, PROJECT));
        press(&mut ide, "Not Now").unwrap();
        ide.tick();
        assert!(ide.modals.form.is_none() && !ide.is_trusted(), "it is asked once");
        ide.paint();
        assert!(ide.geometry.trust_bar.is_some() && ide.scene.nodes.iter().any(|node| node.label == NOTICE));
        ide.ask_trust();
        press(&mut ide, "Trust Folder").unwrap();
        ide.paint();
        assert!(ide.is_trusted() && ide.geometry.trust_bar.is_none());
        assert!(programs(&host).contains(&"gopls".to_string()) && programs(&host).contains(&"git".to_string()), "{:?}", programs(&host));
        assert_eq!(ide.trusted_folders(), [PROJECT]);
    }

    #[test]
    fn running_something_asks_and_goes_on_afterwards() {
        let (mut ide, host) = opened(files());
        press(&mut ide, "Not Now").unwrap();
        assert!(ide.run_command("run.test", Value::Null).unwrap_err().to_string().contains("not trusted"), "no configuration was looked for");
        ide.run_command("run.run", Value::Null).unwrap();
        until(&mut ide, |ide| ide.run.running.is_none());
        assert!(programs(&host).is_empty() && ide.modals.form.as_ref().is_some_and(|form| form.kind == FormKind::Trust));
        press(&mut ide, "Trust Folder").unwrap();
        until(&mut ide, |_| host.displayed_runs().iter().any(|run| run.starts_with("go build")));
    }

    #[test]
    fn folders_opened_before_there_was_a_list_are_trusted() {
        let fs = files().with_file("/user/recent.json", "[\"/home/me/code/app\"]");
        let (mut ide, _) = opened(fs);
        assert!(ide.is_trusted() && ide.modals.form.is_none());
        ide.workspace = None;
        ide.open_folder("/home/me/code/other").unwrap();
        assert!(!ide.is_trusted(), "another one is asked about");
        assert_eq!(ide.trusted_folders(), [PROJECT], "being recent is not enough any more");
    }

    #[test]
    fn a_folder_is_trusted_with_everything_beside_it() {
        let (mut ide, _) = opened(files());
        ide.modals.form.as_mut().unwrap().set("all", "true").unwrap();
        press(&mut ide, "Trust Folder").unwrap();
        assert_eq!(ide.trusted_folders(), ["/home/me/code"]);
        ide.workspace = None;
        ide.open_folder("/home/me/code/other").unwrap();
        assert!(ide.is_trusted());
        ide.trust_copy("/home/me/app-agent");
        assert_eq!(ide.trusted_folders(), ["/home/me/code", "/home/me/app-agent"], "the worktree of an agent");
        ide.distrust_folder().unwrap();
        ide.trust_copy("/home/me/more");
        assert!(!ide.is_trusted() && ide.status.ends_with("/home/me/code"));
        assert_eq!(ide.trusted_folders(), ["/home/me/app-agent"]);
        assert_eq!((around("/home/app"), around("/app"), around("C:/app")), (Some("/home"), None, None), "never a whole drive");
    }

    #[test]
    fn a_file_without_a_folder_asks_for_its_own() {
        let (services, host) = guarded(files());
        let mut ide = Ide::new(services);
        ide.services.gate.set_open(true);
        ide.open_file("/home/me/code/app/main.go").unwrap();
        assert!(!ide.is_trusted() && programs(&host).is_empty());
        assert_eq!(ide.os.trust.untrusted.as_deref(), Some(PROJECT));
        ide.trust_folder(PROJECT).unwrap();
        assert_eq!(programs(&host), ["gopls"]);
    }

    #[test]
    fn an_agent_cannot_trust_a_folder() {
        let (mut ide, _) = opened(files());
        ide.os.trust.cap = Some(Level::Execute);
        assert!(press(&mut ide, "Trust Folder").unwrap_err().starts_with("only the user"));
        assert!(!ide.is_trusted() && ide.modals.form.is_some(), "the user is still asked");
        let pushed = ide.run_command("commands.execute", serde_json::json!({ "command": "vcs.push" })).unwrap_err();
        assert!(pushed.to_string().contains("above the level"), "nor what it may not do otherwise: {pushed}");
        ide.os.trust.cap = Some(Level::System);
        assert!(ide.trust_folder(PROJECT).is_ok());
    }

    #[test]
    fn an_empty_folder_and_the_option_need_no_question() {
        let (services, _) = guarded(files());
        let mut ide = Ide::new(services);
        ide.services.fs.create_dir_all("/home/me/new").unwrap();
        ide.review_trust("/home/me/new");
        assert!(ide.is_trusted() && ide.os.trust.untrusted.is_none());
        ide.services.gate.keep_open();
        ide.workspace = None;
        ide.open_folder(PROJECT).unwrap();
        assert!(ide.is_trusted() && ide.os.trust.untrusted.is_none() && ide.distrust_folder().is_err());
    }
}
