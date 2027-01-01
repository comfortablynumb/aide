//! Language servers beyond those of the built-in languages: the one the
//! settings name, or the first installed of those AIDE knows for the
//! language. When none is installed, AIDE offers to install one.

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem, PopupMode};
use aide_lang::{known_servers, language_id, project_files, KnownServer, ServerSpec};
use aide_lsp::ClientSetup;
use aide_process::CommandSpec;
use aide_runner::{local_program, Surroundings, Venv};
use aide_workspace::{extension_of, file_name_of};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, Sender};

/// For how long a search that found nothing holds.
const LOOK_AGAIN_MS: u64 = 10_000;
/// How long a server keeps running without an open file it is for.
const UNUSED_MS: u64 = 5 * 60_000;
const SWEEP_EVERY_MS: u64 = 30_000;
const PYTHON: &str = "python";

/// What the search for an installed server of a language came to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Look {
    Found(ServerSpec),
    /// Nothing, at this time.
    Nothing(u64),
}

/// A server that is installed: what starts it, and the languages it is
/// for.
struct Found {
    spec: ServerSpec,
    languages: &'static [&'static str],
}

type Finding = (String, Option<Found>);

/// The servers found for the languages without a bundle.
pub(crate) struct Finder {
    looks: BTreeMap<String, Look>,
    /// Languages a server is being searched for.
    searching: BTreeSet<String>,
    /// Languages for which the user was asked whether to install one.
    offered: BTreeSet<String>,
    /// When the open files were looked at for missing servers.
    looked_ms: u64,
    /// The servers that no open file needs, and since when.
    unused: BTreeMap<String, u64>,
    swept_ms: u64,
    inbox: Receiver<Finding>,
    outbox: Sender<Finding>,
}

impl Default for Finder {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { looks: BTreeMap::new(), searching: BTreeSet::new(), offered: BTreeSet::new(), looked_ms: 0, unused: BTreeMap::new(), swept_ms: 0, inbox, outbox }
    }
}

impl Finder {
    fn found(&self, language: &str) -> Option<ServerSpec> {
        match self.looks.get(language) {
            Some(Look::Found(spec)) => Some(spec.clone()),
            _ => None,
        }
    }

    /// Whether it is time to search for a server of `language`.
    fn is_due(&self, language: &str, now: u64) -> bool {
        match self.looks.get(language) {
            _ if self.searching.contains(language) => false,
            None => true,
            Some(Look::Nothing(at)) => now.saturating_sub(*at) >= LOOK_AGAIN_MS,
            Some(Look::Found(_)) => false,
        }
    }

    fn take(&mut self, (language, found): Finding, now: u64) {
        self.searching.remove(&language);

        match found {
            Some(Found { spec, languages }) => {
                for other in languages {
                    self.looks.insert(other.to_string(), Look::Found(spec.clone()));
                }
            }
            None => {
                self.looks.insert(language, Look::Nothing(now));
            }
        }
    }

    /// Forgets what was found, and what was not.
    pub(crate) fn forget(&mut self) {
        self.looks.clear();
    }

    /// The server that was found for `language` is there no more.
    pub(crate) fn lost(&mut self, language: &str) {
        self.looks.remove(language);
    }
}

/// The first server of `language` that is installed.
fn find_server(language: &str, path: &str, around: &Surroundings) -> Option<Found> {
    let installed = |server: &'static KnownServer| {
        let program = local_program(server.program(), path, around)?;
        // One for the whole computer goes by its name, as in the settings.
        let is_global = (around.find_program)(server.program()).is_some_and(|global| global == program);
        let command = if is_global { server.program().to_string() } else { program };
        let spec = ServerSpec { command, args: server.args(), language_id: language.to_string(), also_reads: project_files(language) };
        Some(Found { spec, languages: server.languages })
    };
    known_servers(language).find_map(installed)
}

/// `a, b or c`.
fn one_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => only.to_string(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    }
}

fn to_json(table: Option<toml::Table>) -> Value {
    table.and_then(|table| serde_json::to_value(table).ok()).unwrap_or_default()
}

/// The language as it is written: `Python`, `CSS`.
pub(crate) fn title_of(language: &str) -> String {
    match language {
        "css" | "html" | "json" | "xml" | "yaml" | "toml" | "sql" | "php" | "vhdl" | "awk" | "d" | "r" | "c" => language.to_uppercase(),
        "cpp" => "C++".to_string(),
        "csharp" => "C#".to_string(),
        "fsharp" => "F#".to_string(),
        "javascript" => "JavaScript".to_string(),
        "typescript" => "TypeScript".to_string(),
        "cmake" => "CMake".to_string(),
        "graphql" => "GraphQL".to_string(),
        "ocaml" => "OCaml".to_string(),
        _ => language.chars().take(1).flat_map(char::to_uppercase).chain(language.chars().skip(1)).collect(),
    }
}

impl Ide {
    /// How the server of `language` starts: as the settings say, as its
    /// bundle does, or with the installed one that was found.
    pub(crate) fn server_spec(&self, language: &str) -> Option<ServerSpec> {
        let bundled = self.languages.support(language).map(|support| support.server());

        match (self.settings.server(language).command, bundled) {
            (Some(command), bundled) => {
                let (program, args) = command.split_first()?;
                let also_reads = bundled.flatten().map_or_else(|| project_files(language), |spec| spec.also_reads);
                Some(ServerSpec { command: program.clone(), args: args.to_vec(), language_id: language.to_string(), also_reads })
            }
            (None, Some(spec)) => spec,
            (None, None) => self.lsp.finder.found(language),
        }
    }

    /// Whether the program of a server is installed, or there when it is
    /// given with its folder.
    pub(crate) fn is_there(&self, command: &str) -> bool {
        if !command.contains(['/', '\\']) {
            return self.services.processes.find_program(command).is_some();
        }

        let root = self.workspace.as_ref().map_or("", |workspace| &workspace.root);
        let path = crate::run::resolve_tool_path(root, command);
        ["", std::env::consts::EXE_SUFFIX].iter().any(|ending| self.services.fs.exists(&format!("{path}{ending}")))
    }

    /// What the server is told the language of the file at `path` is.
    pub(crate) fn language_id_of(&self, language: &str, path: &str) -> String {
        let bundled = || Some(self.languages.support(language)?.server()?.language_id);
        self.settings.server(language).language_id.or_else(bundled).unwrap_or_else(|| language_id(language, &extension_of(path)))
    }

    /// Extensions of the files that the server `command` reads.
    pub(crate) fn kinds_read_by(&self, command: &str) -> Vec<String> {
        let bundled = self.languages.registry().all().iter().map(|config| config.name());
        let names: BTreeSet<&str> = bundled.chain(self.settings.served_languages()).chain(self.lsp.finder.looks.keys().map(String::as_str)).collect();
        let mut kinds = Vec::new();

        for name in names {
            let Some(spec) = self.server_spec(name).filter(|spec| spec.command == command) else {
                continue;
            };
            let bundled = self.languages.registry().get(name).map(|config| config.language.extensions.clone());
            let own = self.settings.server(name).extensions.into_iter().map(|extension| extension.trim_start_matches('.').to_string());
            kinds.extend(bundled.unwrap_or_else(|| aide_syntax::extensions_of(name).iter().map(|extension| extension.to_string()).collect()));
            kinds.extend(own.chain(spec.also_reads));
        }

        kinds
    }

    /// The command that starts a server for the file at `path`.
    pub(crate) fn server_command(&self, language: &str, spec: &ServerSpec, (root, path): (Option<&str>, &str)) -> CommandSpec {
        let mut command = CommandSpec::new(&spec.command).args(spec.args.clone());
        command.cwd = root.map(str::to_string);

        // Every server for Python finds the packages of the environment
        // it would be started in.
        if language == PYTHON {
            self.programs(path).around(|around| {
                if let Some(venv) = Venv::around(path, around) {
                    venv.activate(&mut command, around.search_path);
                }
            });
        }

        command
    }

    /// What the server of `language` is told about AIDE, and its
    /// settings.
    pub(crate) fn client_setup(&self, language: &str, command: &str) -> ClientSetup {
        let own = self.settings.server(language);
        let options = if own.options.is_some() { to_json(own.options) } else { self.server_options(command) };
        ClientSetup { options, settings: to_json(own.settings), full: self.languages.support(language).is_none() }
    }

    /// Searches for an installed server of `language`, on another
    /// thread. [`Ide::drain_servers`] starts it.
    pub(crate) fn look_for_server(&mut self, language: &str, path: &str) {
        let named = self.settings.server(language).command.is_some() || self.languages.support(language).is_some();
        let has_any = !named && known_servers(language).next().is_some();

        if !has_any || !self.lsp.finder.is_due(language, self.services.clock.now_ms()) || !self.may_serve(path) {
            return;
        }

        self.lsp.finder.searching.insert(language.to_string());
        let (programs, outbox, waker) = (self.programs(path), self.lsp.finder.outbox.clone(), self.waker.clone());
        let (language, path) = (language.to_string(), path.to_string());
        self.services.background.spawn(Box::new(move || {
            let found = programs.around(|around| find_server(&language, &path, around));
            let _ = outbox.send((language, found));
            waker();
        }));
    }

    /// Starts the servers that were found for the files that are open.
    pub(crate) fn drain_servers(&mut self) {
        while let Ok(finding) = self.lsp.finder.inbox.try_recv() {
            let languages: Vec<&str> = finding.1.as_ref().map(|found| found.languages.to_vec()).unwrap_or_default();
            self.lsp.finder.take(finding, self.services.clock.now_ms());

            for index in self.editors.document_tabs() {
                let language = self.editors.document(index).and_then(|document| document.language.clone());

                if language.is_some_and(|language| languages.contains(&language.as_str())) {
                    self.lsp_open(index);
                }
            }
        }
    }

    /// Looks again for the servers that open files lack: programs may
    /// have been installed meanwhile.
    pub(crate) fn look_for_missing_servers(&mut self) {
        let now = self.services.clock.now_ms();

        if now.saturating_sub(self.lsp.finder.looked_ms) >= LOOK_AGAIN_MS {
            self.lsp.finder.looked_ms = now;
            self.open_unserved();
        }
    }

    /// The same at once, after an installer ran.
    pub(crate) fn installed_something(&mut self) {
        self.lsp.finder.looks.retain(|_, look| matches!(look, Look::Found(_)));
        self.open_unserved();
    }

    /// Hands the open files that have no server to one, if there is one
    /// by now.
    fn open_unserved(&mut self) {
        let mut seen = BTreeSet::new();

        for index in self.editors.document_tabs() {
            let language = self.editors.document(index).and_then(|document| document.language.clone());

            if language.is_some_and(|language| !self.lsp.is_served(&language) && seen.insert(language)) {
                self.lsp_open(index);
            }
        }
    }

    /// Stops the servers that no open file has needed for a while, as
    /// each holds memory. Those of the built-in languages stay: they know
    /// the whole project and take long to start.
    pub(crate) fn stop_unused_servers(&mut self) {
        let now = self.services.clock.now_ms();

        if now.saturating_sub(self.lsp.finder.swept_ms) < SWEEP_EVERY_MS {
            return;
        }

        self.lsp.finder.swept_ms = now;
        let guests = self.lsp.status().into_iter().map(|(host, _)| host).filter(|host| self.languages.support(host).is_none());
        let unused: Vec<String> = guests.filter(|host| !self.editors.documents().any(|document| self.is_served_by(document, host))).collect();
        self.lsp.finder.unused.retain(|host, _| unused.contains(host));

        for host in unused {
            let since = *self.lsp.finder.unused.entry(host.clone()).or_insert(now);

            if now.saturating_sub(since) >= UNUSED_MS {
                self.lsp.stop_host(&host);
            }
        }
    }

    /// The language of the active file when a server could serve it and
    /// none is installed.
    fn unserved_language(&self) -> Option<String> {
        let language = self.editors.active_document()?.language.clone()?;
        let missing = match self.server_spec(&language) {
            Some(spec) => !self.is_there(&spec.command),
            None => matches!(self.lsp.finder.looks.get(&language), Some(Look::Nothing(_))),
        };
        (missing && !self.lsp.is_served(&language)).then_some(language)
    }

    /// The servers of `language` that can be installed here, with the
    /// command that does it.
    pub(crate) fn installable_servers(&self, language: &str) -> Vec<(String, String)> {
        let names = match self.server_spec(language) {
            Some(spec) => vec![spec.command],
            None => known_servers(language).map(|server| server.program().to_string()).collect(),
        };
        names.into_iter().filter_map(|name| self.installer_of(&name).map(|command| (name, command))).collect()
    }

    /// The rows of the offer: one per server that can be installed.
    pub(crate) fn server_offer_items(&self, query: &str) -> Vec<PopupItem> {
        let servers = self.unserved_language().map(|language| self.installable_servers(&language)).unwrap_or_default();
        let row = |(name, command): (String, String)| PopupItem { label: format!("Install {name}"), detail: command, action: PopupAction::InstallTool(name) };
        servers.into_iter().filter(|(name, _)| name.contains(query.trim())).map(row).collect()
    }

    /// Offers to install a server for the active file.
    pub fn offer_server(&mut self) -> Result<(), String> {
        let language = self.editors.active_document().and_then(|document| document.language.clone()).ok_or("no file of a known language is open")?;

        if self.lsp.is_served(&language) {
            return Err(format!("{} has a language server already", title_of(&language)));
        }

        if self.installable_servers(&language).is_empty() {
            return Err(self.why_no_answer());
        }

        self.lsp.finder.looks.entry(language.clone()).or_insert(Look::Nothing(0));
        self.lsp.finder.offered.insert(language);
        crate::commands::open_popup(self, PopupMode::ServerOffer);
        Ok(())
    }

    /// Why no server took a request about the active file.
    pub(crate) fn why_no_answer(&self) -> String {
        let language = self.editors.active_document().and_then(|document| document.language.as_deref());

        match language {
            Some(language) if self.lsp.is_ready(language) => "The language server is still loading the project: try again in a moment".to_string(),
            Some(language) if self.lsp.is_served(language) => "The language server is starting: try again in a moment".to_string(),
            Some(language) => self.why_no_server(language),
            None => "No language server is ready for this file".to_string(),
        }
    }

    fn why_no_server(&self, language: &str) -> String {
        let (title, names) = (title_of(language), known_servers(language).map(KnownServer::program).collect::<Vec<_>>());

        if !self.is_trusted() {
            return "No language server runs in a folder that is not trusted".to_string();
        }

        match self.settings.server(language).command.as_deref() {
            Some([]) => return format!("The settings turn the language server for {title} off"),
            Some([program, ..]) => {
                let problem = if self.is_there(program) { "did not start" } else { "is not installed" };
                return format!("{}, the language server for {title} in the settings, {problem}", file_name_of(program));
            }
            None => {}
        }

        match self.server_spec(language) {
            Some(_) => "No language server is ready for this file".to_string(),
            None if names.is_empty() => format!("AIDE knows no language server for {title}; settings.toml can name one under [servers.{language}]"),
            None if !self.lsp.finder.looks.contains_key(language) => format!("Looking for a language server for {title}: try again in a moment"),
            None => format!("No language server for {title} is installed: AIDE uses {}", one_of(&names)),
        }
    }

    /// Says why a request could not be made; the first time a server is
    /// missing that AIDE can install, it offers that.
    pub(crate) fn no_answer(&mut self) {
        self.set_status(self.why_no_answer());
        let missing = self.unserved_language().filter(|language| self.is_trusted() && !self.lsp.finder.offered.contains(language));

        if missing.is_some() {
            // Without anything to install the status says enough.
            let _ = self.offer_server();
        }

        // One may have been installed meanwhile.
        if let Some((language, path)) = self.editors.active_document().and_then(|document| document.language.clone().zip(document.path.clone())) {
            self.look_for_server(&language, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp_files::tests::{server, Project};
    use aide_process::MockProcessHost;
    use aide_workspace::MemoryFs;
    use serde_json::json;

    /// A computer that has `npm` but no server.
    fn without_server(path: &str) -> Project {
        let host = MockProcessHost::new().installed("npm").on("/w/node_modules/.bin/pyright-langserver", server("pyright"));
        Project::open(MemoryFs::new().with_file(path, "total = 1\n"), host, path)
    }

    #[test]
    fn a_known_server_serves_a_language_without_a_bundle() {
        let mut project = Project::new("pylsp", &["/w/app.py", "/w/lib.py"]);
        let hello = project.first_told("initialize");
        assert_eq!(hello["capabilities"]["textDocument"]["completion"]["completionItem"]["snippetSupport"], json!(true));
        assert_eq!(project.first_told("textDocument/didOpen")["textDocument"]["languageId"], json!("python"));
        assert!(
            ["py", "pyi", "toml"].iter().all(|kind| project.ide.kinds_to_follow().iter().any(|followed| followed == kind)),
            "{:?}",
            project.ide.kinds_to_follow()
        );
        project.ide.open_file("/w/lib.py").unwrap();
        project.until("the second file", |project| project.told("textDocument/didOpen").len() == 2);
        assert_eq!(project.ide.lsp.status().len(), 1, "one server for both files");
    }

    #[test]
    fn the_projects_own_server_comes_first_in_its_environment() {
        let fs = ["app.py", ".venv/pyvenv.cfg", ".venv/bin/pylsp"].iter().fold(MemoryFs::new(), |fs, file| fs.with_file(&format!("/w/{file}"), ""));
        let mut project = Project::open(fs, MockProcessHost::new().installed("pylsp").on("/w/.venv/bin/pylsp", server("pylsp")), "/w/app.py");
        project.until_ready();
        let started = project.host.runs.lock().unwrap()[0].clone();
        assert_eq!((started.program.as_str(), started.cwd.as_deref()), ("/w/.venv/bin/pylsp", Some("/w")));
        assert!(started.env.contains(&("VIRTUAL_ENV".to_string(), "/w/.venv".to_string())), "{:?}", started.env);
    }

    #[test]
    fn the_settings_name_servers_also_of_unknown_languages() {
        let settings = "[servers.odin]\ncommand = [\"ols\", \"--stdio\"]\nextensions = [\"odin\"]\noptions = { checker = true }\n[servers.odin.settings.ols]\nlint = 2\n[servers.python]\ncommand = []\n";
        let fs = MemoryFs::new().with_file("/w/a.odin", "").with_file("/w/a.py", "").with_file("/w/.aide/settings.toml", settings);
        let host = MockProcessHost::new().installed("ols").installed("pylsp").on("ols --stdio", server("ols"));
        let mut project = Project::open(fs, host, "/w/a.odin");
        project.until_ready();
        assert_eq!(project.first_told("initialize")["initializationOptions"], json!({ "checker": true }));
        assert_eq!(project.first_told("workspace/didChangeConfiguration")["settings"], json!({ "ols": { "lint": 2 } }));
        assert_eq!(project.first_told("textDocument/didOpen")["textDocument"]["languageId"], json!("odin"));
        assert_eq!(project.ide.kinds_to_follow(), ["odin"]);
        project.ide.open_file("/w/a.py").unwrap();
        assert_eq!((project.ide.lsp.status().len(), project.ide.why_no_answer().as_str()), (1, "The settings turn the language server for Python off"));
    }

    #[test]
    fn a_missing_server_is_offered_once_and_started_when_it_is_there() {
        let mut project = without_server("/w/app.py");
        project.ide.tick();
        project.ide.run_command("nav.go_to_definition", Value::Null).unwrap();
        assert!(project.ide.status.starts_with("No language server for Python is installed: AIDE uses basedpyright-langserver, "), "{}", project.ide.status);
        let popup = project.ide.popup.clone().unwrap();
        assert_eq!((popup.mode, popup.items.len(), popup.items[0].detail.as_str()), (PopupMode::ServerOffer, 1, "npm install -g pyright"));
        project.ide.close_popup();
        project.ide.run_command("nav.go_to_definition", Value::Null).unwrap();
        assert!(project.ide.popup.is_none(), "asked once");
        project.ide.services.fs.create_dir_all("/w/node_modules/.bin").unwrap();
        ["pyright-langserver", "pyright-langserver.cmd"]
            .iter()
            .for_each(|name| project.ide.services.fs.write(&format!("/w/node_modules/.bin/{name}"), b"").unwrap());
        project.ide.tick();
        project.ide.installed_something();
        project.ide.tick();
        assert_eq!(project.ide.lsp.status().len(), 1);
    }

    #[test]
    fn a_language_nobody_serves_says_what_to_do() {
        let mut project = without_server("/w/list.bas");
        project.ide.edit(aide_editor::EditorAction::Insert("x".into()));
        assert!(project.ide.offer_server().is_err());
        let other = without_server("/w/a.jl");
        assert_eq!(other.ide.why_no_answer(), "AIDE knows no language server for Julia; settings.toml can name one under [servers.julia]");
    }

    #[test]
    fn a_server_no_open_file_needs_stops_after_a_while() {
        let mut project = Project::new("pylsp", &["/w/app.py", "/w/notes.txt"]);
        project.ide.close_tab(0);
        project.clock.advance_ms(SWEEP_EVERY_MS);
        project.ide.rest_tick();
        project.clock.advance_ms(UNUSED_MS - 1);
        project.ide.rest_tick();
        assert_eq!(project.ide.lsp.status().len(), 1);
        project.clock.advance_ms(SWEEP_EVERY_MS);
        project.ide.rest_tick();
        assert!(project.ide.lsp.status().is_empty());
        let mut built_in = Project::new("gopls", &["/w/main.go"]);
        built_in.ide.close_tab(0);
        built_in.clock.advance_ms(SWEEP_EVERY_MS);
        built_in.ide.rest_tick();
        built_in.clock.advance_ms(UNUSED_MS + SWEEP_EVERY_MS);
        built_in.ide.rest_tick();
        assert_eq!(built_in.ide.lsp.status().len(), 1, "it knows the whole project");
    }

    #[test]
    fn settings_saved_in_a_tab_apply_at_once() {
        let mut project = Project::new("pylsp", &["/w/app.py", "/w/.aide/settings.toml"]);
        let tab = project.ide.open_file("/w/.aide/settings.toml").unwrap();
        project.ide.edit(aide_editor::EditorAction::Insert("[servers.python]\ncommand = [".into()));
        project.ide.save_tab(tab).unwrap();
        assert_eq!(project.ide.lsp.status().len(), 1, "a mistake changes nothing");
        project.ide.edit(aide_editor::EditorAction::Insert("]".into()));
        project.ide.save_tab(tab).unwrap();
        assert!(project.ide.lsp.status().is_empty());
    }

    #[test]
    fn a_language_added_in_the_settings_reaches_the_files_that_are_open() {
        let fs = MemoryFs::new().with_file("/w/a.odin", "").with_file("/w/b.toml", "").with_file("/w/.aide/settings.toml", "");
        let mut project = Project::open(fs, MockProcessHost::new().installed("ols").on("ols", server("ols")), "/w/a.odin");
        project.ide.open_file("/w/b.toml").unwrap();
        let tab = project.ide.open_file("/w/.aide/settings.toml").unwrap();
        let languages = |project: &Project| [0, 1].map(|tab| project.ide.editors.document(tab).unwrap().language.clone());
        let toml = Some("toml".to_string());
        assert_eq!(languages(&project), [None, toml.clone()]);
        project.ide.edit(aide_editor::EditorAction::Insert("[servers.odin]\ncommand = [\"ols\"]\nextensions = [\"odin\"]\n".into()));
        project.ide.save_tab(tab).unwrap();
        project.until_ready();
        assert_eq!(languages(&project), [Some("odin".to_string()), toml.clone()]);
        assert_eq!(project.first_told("textDocument/didOpen")["textDocument"]["languageId"], json!("odin"));
        project.ide.edit(aide_editor::EditorAction::SelectAll);
        project.ide.edit(aide_editor::EditorAction::Insert("# none\n".into()));
        project.ide.save_tab(tab).unwrap();
        assert_eq!((languages(&project), project.ide.lsp.status().len()), ([None, toml], 0));
    }
}
