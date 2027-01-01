//! Language servers: lifecycle, document sync and incoming events.

use crate::cpp_build::CLANGD;
use crate::ide::Ide;
use crate::run::Location;
use aide_lsp::{
    CompletionItem, Diagnostic, DiagnosticSeverity, FileEdits, LanguageServer, LspEvent, LspLocation, LspPosition, Outbox, Pending, Request, SymbolInfo,
};
use aide_process::{JsonStream, StreamEvent};
use aide_runner::{Problem, Severity};
use aide_text::{Edit, EditSelections, Rope, RopeExt, Transaction};
use aide_workspace::{file_name_of, parent_of};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const MAX_CRASHES: u32 = 3;
const MAX_LOG: usize = 200;

struct StreamOutbox(Arc<JsonStream>);

impl Outbox for StreamOutbox {
    fn send(&self, message: Value) {
        self.0.send(message);
    }
}

struct Session {
    server: LanguageServer,
    stream: Arc<JsonStream>,
    /// The program that runs.
    command: String,
    /// Distinguishes this session's events from those of one it replaced.
    generation: u64,
}

/// The completion list shown at the caret.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub path: String,
    pub items: Vec<CompletionItem>,
    /// Indices into `items` matching what has been typed, best first.
    pub shown: Vec<usize>,
    pub selected: usize,
    /// Offset where the word being completed starts.
    pub anchor: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverInfo {
    pub text: String,
    /// Offset the documentation belongs to; the tooltip is drawn there.
    pub offset: usize,
}

/// A result row of Find Usages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub location: Location,
    pub text: String,
}

pub struct LspState {
    sessions: BTreeMap<String, Session>,
    /// Languages served by the session of another one: C++ by that of C,
    /// or the other way around, whichever was opened first.
    shared: BTreeMap<String, String>,
    crashes: BTreeMap<String, u32>,
    pub diagnostics: BTreeMap<String, Vec<Problem>>,
    /// Bumped whenever a server publishes diagnostics.
    pub diagnostics_generation: u64,
    pub completion: Option<Completion>,
    pub(crate) imports: crate::imports::ImportState,
    pub hover: Option<HoverInfo>,
    pub symbols: Vec<SymbolInfo>,
    pub usages: Vec<Usage>,
    /// The call hierarchy shown in place of the usages, and which way the
    /// one asked for goes.
    pub calls: Option<crate::calls::CallTree>,
    /// What the hierarchy that was asked for last shows.
    pub relation: crate::calls::Relation,
    pub occurrences: crate::occurrences::Occurrences,
    /// Diagnostics as the servers sent them, by file; fixes are matched against them.
    pub raw_diagnostics: BTreeMap<String, Vec<Diagnostic>>,
    /// Quick fixes offered last, and the file they are for.
    pub actions: Vec<aide_lsp::CodeAction>,
    pub actions_path: Option<String>,
    pub signature: Option<crate::quickfix::SignatureTip>,
    pub workspace_symbols: Vec<SymbolInfo>,
    /// Formatting requests after which the file is saved.
    pub(crate) save_after: BTreeSet<(String, u64)>,
    /// Those made for some lines of a file only.
    pub(crate) format_lines: crate::format_lines::FormatRequests,
    /// Where the pending rename prompt applies.
    pub rename_at: Option<(String, LspPosition)>,
    /// Changes of several files at once.
    pub(crate) refactor: crate::refactor::Refactor,
    /// Requests made by tools: their answers are kept for the waiting tool.
    tool_requests: BTreeSet<(String, u64)>,
    pub tool_results: BTreeMap<(String, u64), LspEvent>,
    pub log: Vec<String>,
    generation: u64,
    /// Whether the servers were stopped because nobody uses the instance.
    pub rest: crate::rest::Rest,
    pub(crate) followed: crate::lsp_files::Followed,
    pub(crate) finder: crate::servers::Finder,
    /// Questions for the problems of a file.
    pub(crate) asked_problems: crate::refresh::Refresh,
    inbox: Receiver<(String, u64, StreamEvent)>,
    outbox: Arc<Mutex<Sender<(String, u64, StreamEvent)>>>,
}

impl Default for LspState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            sessions: BTreeMap::new(),
            shared: BTreeMap::new(),
            crashes: BTreeMap::new(),
            diagnostics: BTreeMap::new(),
            diagnostics_generation: 0,
            completion: None,
            imports: Default::default(),
            hover: None,
            symbols: Vec::new(),
            usages: Vec::new(),
            calls: None,
            relation: Default::default(),
            occurrences: Default::default(),
            raw_diagnostics: BTreeMap::new(),
            actions: Vec::new(),
            actions_path: None,
            signature: None,
            workspace_symbols: Vec::new(),
            save_after: BTreeSet::new(),
            format_lines: Default::default(),
            rename_at: None,
            refactor: Default::default(),
            tool_requests: BTreeSet::new(),
            tool_results: BTreeMap::new(),
            log: Vec::new(),
            generation: 0,
            rest: crate::rest::Rest::default(),
            followed: Default::default(),
            finder: Default::default(),
            asked_problems: Default::default(),
            inbox,
            outbox: Arc::new(Mutex::new(outbox)),
        }
    }
}

impl LspState {
    /// Name and readiness of every running server.
    pub fn status(&self) -> Vec<(String, bool)> {
        self.sessions.iter().map(|(language, session)| (language.clone(), session.server.is_ready())).collect()
    }

    /// The language under which the server of `language` runs.
    pub(crate) fn host_of<'a>(&'a self, language: &'a str) -> &'a str {
        self.shared.get(language).map_or(language, String::as_str)
    }

    fn session(&self, language: &str) -> Option<&Session> {
        self.sessions.get(self.host_of(language))
    }

    fn session_mut(&mut self, language: &str) -> Option<&mut Session> {
        self.sessions.get_mut(self.shared.get(language).map_or(language, String::as_str))
    }

    /// Whether no file was edited since the request about it was sent.
    pub(crate) fn is_current(&self, pending: &Pending) -> bool {
        self.sessions.values().all(|session| session.server.is_current(pending))
    }

    /// Programs of the servers that are ready to hear about files.
    pub(crate) fn listening(&self) -> Vec<String> {
        self.sessions.values().filter(|session| session.server.is_ready()).map(|session| session.command.clone()).collect()
    }

    /// The server that `command` started.
    pub(crate) fn server_of(&mut self, command: &str) -> Option<&mut LanguageServer> {
        self.sessions.values_mut().find(|session| session.command == command).map(|session| &mut session.server)
    }

    /// Whether the server of `language` tells problems only when asked.
    pub(crate) fn keeps_problems(&self, language: &str) -> bool {
        self.session(language).is_some_and(|session| session.server.keeps_problems())
    }

    /// Whether a server for `language` was started.
    pub(crate) fn is_served(&self, language: &str) -> bool {
        self.session(language).is_some()
    }

    pub fn is_ready(&self, language: &str) -> bool {
        self.session(language).is_some_and(|session| session.server.is_ready())
    }

    pub fn trigger_characters(&self, language: &str) -> &[String] {
        self.session(language).map_or(&[], |session| session.server.trigger_characters())
    }

    fn log(&mut self, line: String) {
        if self.log.len() >= MAX_LOG {
            self.log.remove(0);
        }

        self.log.push(line);
    }

    /// Whether the server that `command` starts is running.
    pub(crate) fn runs(&self, command: &str) -> bool {
        self.sessions.values().any(|session| session.command == command)
    }

    /// Ends the server that `command` started.
    fn stop(&mut self, command: &str) {
        let of: Vec<String> = self.sessions.iter().filter(|(_, session)| session.command == command).map(|(language, _)| language.clone()).collect();

        of.iter().for_each(|language| self.stop_host(language));
    }

    /// Ends the server that runs under `language`.
    pub(crate) fn stop_host(&mut self, language: &str) {
        self.shared.retain(|_, host| host != language);
        self.crashes.remove(language);

        if let Some(session) = self.sessions.remove(language) {
            session.stream.kill();
        }
    }

    pub fn stop_all(&mut self) {
        self.shared.clear();

        for session in std::mem::take(&mut self.sessions).into_values() {
            session.stream.kill();
        }
    }
}

/// Converts a protocol position to a 1-based location, exactly when the
/// file's text is at hand and by assuming ASCII otherwise.
pub fn to_location(path: &str, position: LspPosition, rope: Option<&Rope>) -> Location {
    let column = match rope {
        Some(rope) => rope.offset_to_point(position.to_offset(rope)).column,
        None => position.character,
    };
    Location { path: path.to_string(), line: position.line + 1, column: column + 1 }
}

fn to_problem(path: &str, diagnostic: &Diagnostic, rope: Option<&Rope>, language: &str) -> Problem {
    let location = to_location(path, diagnostic.range.start, rope);
    let severity = match diagnostic.severity {
        DiagnosticSeverity::Error => Severity::Error,
        DiagnosticSeverity::Warning => Severity::Warning,
        DiagnosticSeverity::Info => Severity::Info,
        DiagnosticSeverity::Hint => Severity::Hint,
    };
    let source = if diagnostic.source.is_empty() { language.to_string() } else { diagnostic.source.clone() };
    Problem { severity, message: diagnostic.message.clone(), path: location.path, line: location.line, column: location.column, source }
}

/// The timer an event of a language server is measured under.
fn event_kind(event: &LspEvent) -> &'static str {
    match event {
        LspEvent::Tokens { .. } => "lsp.event.semantic_tokens",
        LspEvent::Diagnostics { .. } => "lsp.event.diagnostics",
        LspEvent::Symbols { .. } => "lsp.event.symbols",
        LspEvent::Hints { .. } => "lsp.event.inlay_hints",
        LspEvent::Locations { .. } => "lsp.event.locations",
        LspEvent::Completions { .. } | LspEvent::Resolved { .. } => "lsp.event.completions",
        LspEvent::WorkDone => "lsp.event.work_done",
        _ => "lsp.event.other",
    }
}

impl Ide {
    /// Starts the language server of `language` unless it runs, is not
    /// installed, or keeps crashing.
    /// `path` is a file it is needed for.
    fn ensure_server(&mut self, language: &str, path: &str) -> bool {
        if self.lsp.session(language).is_some() {
            return true;
        }

        let Some(spec) = self.server_spec(language) else {
            self.look_for_server(language, path);
            return false;
        };
        let running = self.lsp.sessions.iter().find(|(_, session)| session.command == spec.command).map(|(host, _)| host.clone());
        self.lsp.shared.remove(language);

        if let Some(host) = running {
            self.lsp.shared.insert(language.to_string(), host);
            return true;
        }

        let crashed_out = self.lsp.crashes.get(language).copied().unwrap_or(0) >= MAX_CRASHES;

        if !self.is_there(&spec.command) {
            self.lsp.finder.lost(language);
            return false;
        }

        if crashed_out || !self.may_serve(path) {
            return false;
        }

        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).or(parent_of(path)).map(str::to_string);
        let mut command = self.server_command(language, &spec, (root.as_deref(), path));

        if spec.command == CLANGD {
            command.args.extend(self.clangd_arguments());
        }

        let child = match self.services.processes.spawn(&command) {
            Ok(child) => child,
            Err(error) => {
                self.lsp.crashes.insert(language.to_string(), MAX_CRASHES);
                self.set_status(error.to_string());
                return false;
            }
        };
        self.keep_session(language, (child, root, spec.command));
        true
    }

    /// Keeps the server that was started and listens to it.
    fn keep_session(&mut self, language: &str, (child, root, command): (aide_process::SharedChild, Option<String>, String)) {
        self.lsp.generation += 1;
        let generation = self.lsp.generation;
        let (outbox, waker, name) = (self.lsp.outbox.clone(), self.waker.clone(), language.to_string());
        let stream = Arc::new(JsonStream::start(
            child,
            Arc::new(move |event| {
                if let Ok(outbox) = outbox.lock() {
                    let _ = outbox.send((name.clone(), generation, event));
                }

                waker();
            }),
        ));
        let setup = self.client_setup(language, &command);
        let server = LanguageServer::with_setup(Box::new(StreamOutbox(stream.clone())), root.as_deref(), std::process::id(), setup);
        self.set_status(format!("Starting {}…", file_name_of(&command)));
        self.lsp.sessions.insert(language.to_string(), Session { server, stream, command, generation });
    }

    /// Tells the language server about a newly opened tab.
    pub(crate) fn lsp_open(&mut self, index: usize) {
        let Some(document) = self.editors.document(index) else {
            return;
        };
        let (Some(path), Some(language)) = (document.path.clone(), document.language.clone()) else {
            return;
        };

        if ["c", "cpp"].contains(&language.as_str()) {
            self.want_flags(&path);
        }

        if self.ensure_server(&language, &path) {
            let text = self.editors.document(index).map(|document| document.buffer().text()).unwrap_or_default();
            let language_id = self.language_id_of(&language, &path);

            if let Some(session) = self.lsp.session_mut(&language) {
                session.server.did_open(&path, &language_id, &text);
            }

            self.request_problems(&path);
        }
    }

    pub(crate) fn lsp_saved(&mut self, path: &str, language: Option<&str>) {
        if let Some(session) = language.and_then(|language| self.lsp.session_mut(language)) {
            session.server.did_save(path);
        }

        self.request_lenses(path);
    }

    pub(crate) fn lsp_closed(&mut self, path: &str, language: Option<&str>) {
        if let Some(session) = language.and_then(|language| self.lsp.session_mut(language)) {
            session.server.did_close(path);
        }

        self.lsp.diagnostics.remove(path);
    }

    /// Stops every language server and starts the ones the open files need.
    pub fn restart_language_servers(&mut self) {
        self.lsp.stop_all();
        self.lsp.crashes.clear();
        self.lsp.diagnostics.clear();
        self.lsp.raw_diagnostics.clear();
        self.lsp.finder.forget();
        self.clear_server_views();

        for index in self.editors.document_tabs() {
            self.lsp_open(index);
        }

        self.set_status("Language servers restarted");
    }

    /// Starts one server again, and opens its files there.
    pub(crate) fn restart_server(&mut self, command: &str) {
        self.lsp.stop(command);
        self.clear_server_views();

        for index in self.editors.document_tabs() {
            let language = self.editors.document(index).and_then(|document| document.language.clone());

            if language.and_then(|language| self.server_spec(&language)).is_some_and(|spec| spec.command == command) {
                self.lsp_open(index);
            }
        }
    }

    /// Sends the edits made since the last call to the language servers.
    pub(crate) fn lsp_sync(&mut self) {
        let lsp = &mut self.lsp;
        let mut edited = Vec::new();

        for document in self.editors.documents_mut() {
            let changes = document.take_changes();
            let Some(path) = document.path.clone().filter(|_| !changes.is_empty()) else {
                continue;
            };

            if let Some(session) = document.language.as_ref().and_then(|language| lsp.session_mut(language)) {
                session.server.did_change(&path, &changes, || document.buffer().text());
            }

            edited.push((path, changes));
        }

        for (path, changes) in edited {
            self.breakpoints_follow(&path, &changes);
            self.bookmarks_follow(&path, &changes);
            self.edits_follow(&path, &changes);
            self.hints_follow(&path, &changes);
            self.tokens_follow(&path, &changes);
            self.coverage_forget(&path);
            self.lenses_follow(&path, &changes);
            self.request_hints(&path);
        }
    }

    /// Sends a request about the document in tab `index`; `None` without a
    /// ready server.
    pub(crate) fn lsp_request(&mut self, index: usize, request: Request, params: Value, from_tool: bool) -> Option<(String, u64)> {
        self.lsp_sync();
        let document = self.editors.document(index)?;
        let (path, language) = (document.path.clone()?, document.language.clone()?);
        let host = self.lsp.host_of(&language).to_string();
        let session = self.lsp.sessions.get_mut(&host).filter(|session| session.server.is_ready() && !session.server.is_behind(request, &path))?;
        let key = (host, session.server.request(request, &path, params));

        if from_tool {
            self.lsp.tool_requests.insert(key.clone());
        }

        Some(key)
    }

    /// Asks the server of `language` something that is about no tab.
    pub(crate) fn ask_server(&mut self, language: &str, request: Request, (path, params): (&str, Value)) -> Option<u64> {
        self.lsp_sync();
        let session = self.lsp.session_mut(language).filter(|session| session.server.is_ready() && !session.server.is_behind(request, path))?;
        Some(session.server.request(request, path, params))
    }

    /// Applies everything the language servers sent.
    pub(crate) fn drain_lsp_events(&mut self) {
        self.drain_servers();

        while let Ok((language, generation, event)) = self.lsp.inbox.try_recv() {
            if self.lsp.sessions.get(&language).is_none_or(|session| session.generation != generation) {
                continue;
            }

            match event {
                StreamEvent::Message(message) => self.lsp_message(&language, &message),
                StreamEvent::Stderr(line) => self.lsp.log(format!("[{language}] {line}")),
                StreamEvent::Closed => self.lsp_exited(&language),
            }
        }
    }

    fn lsp_message(&mut self, language: &str, message: &Value) {
        let Some(session) = self.lsp.sessions.get_mut(language) else {
            return;
        };

        let started = self.os.dev.is_enabled().then(|| self.services.clock.now_us());
        let events = session.server.handle(message);
        self.timed("lsp.decode", started);

        for event in events {
            let (started, kind) = (self.timer(), event_kind(&event));
            self.lsp_event(language, event);
            self.timed(kind, started);
        }

        self.request_redraw();
    }

    fn lsp_exited(&mut self, language: &str) {
        if self.lsp.sessions.remove(language).is_none() {
            return;
        }

        *self.lsp.crashes.entry(language.to_string()).or_default() += 1;
        self.lsp.diagnostics.clear();
        self.clear_server_views();
        // What it wrote last usually tells why.
        let said = self.lsp.log.last().and_then(|line| line.strip_prefix(&format!("[{language}] "))).map(|line| format!(": {line}"));
        self.set_status(format!("The {language} language server stopped{}", said.unwrap_or_default()));
        let open: Vec<usize> =
            (0..self.editors.tabs.len()).filter(|index| self.editors.document(*index).is_some_and(|document| self.is_served_by(document, language))).collect();

        for index in open {
            self.lsp_open(index);
        }
    }

    /// Whether the server that runs under `host` is the one of a document.
    pub(crate) fn is_served_by(&self, document: &aide_editor::Document, host: &str) -> bool {
        document.language.as_deref().is_some_and(|language| self.lsp.host_of(language) == host)
    }

    fn lsp_event(&mut self, language: &str, event: LspEvent) {
        let id = match &event {
            LspEvent::Completions { pending, .. } | LspEvent::Hover { pending, .. } | LspEvent::Locations { pending, .. } => Some(pending.id),
            LspEvent::Symbols { pending, .. } | LspEvent::Edits { pending, .. } | LspEvent::Failed { pending, .. } => Some(pending.id),
            LspEvent::Actions { pending, .. } | LspEvent::Signature { pending, .. } | LspEvent::Done { pending } => Some(pending.id),
            LspEvent::Hints { pending, .. } | LspEvent::Tokens { pending, .. } | LspEvent::Problems { pending, .. } => Some(pending.id),
            LspEvent::Highlights { pending, .. } | LspEvent::Calls { pending, .. } | LspEvent::Resolved { pending, .. } => Some(pending.id),
            _ => None,
        };
        let key = id.map(|id| (language.to_string(), id));

        if let Some(key) = key.clone().filter(|key| self.lsp.tool_requests.remove(key)) {
            self.lsp.tool_results.insert(key, event);
            return;
        }

        if key.as_ref().is_some_and(|key| self.lens_event(key, &event)) {
            return;
        }

        if let Some(asked) = key.as_ref().and_then(|key| self.lsp.format_lines.remove(key)) {
            return self.finish_format_lines(event, &asked);
        }

        let save_after = key.as_ref().is_some_and(|key| self.lsp.save_after.remove(key));
        let path = match &event {
            LspEvent::Edits { pending, .. } | LspEvent::Failed { pending, .. } if save_after => Some(pending.path.clone()),
            _ => None,
        };
        self.lsp_plain_event(language, event);

        if let Some(index) = path.and_then(|path| self.editors.find_path(&path)) {
            if let Err(error) = self.save_tab(index) {
                self.set_status(error.to_string());
            }
        }
    }

    fn lsp_plain_event(&mut self, language: &str, event: LspEvent) {
        match event {
            LspEvent::Ready => {
                self.set_status(format!("The {language} language server is ready"));
                self.os.tree_watch.look_soon();
                self.refresh_server_views_of_open_files();
            }
            LspEvent::Diagnostics { path, items } => {
                self.store_diagnostics(language, &path, &items);
                self.refresh_server_views(&path);
                self.recount_lenses(&path);
            }
            LspEvent::WorkDone => {
                self.recount_open_files(language);
                self.refresh_server_views_of_open_files();
            }
            LspEvent::Refresh => self.refresh_server_views_of_open_files(),
            LspEvent::Problems { pending, items } => self.problems_came(language, &pending.path, &items),
            LspEvent::Failed { pending, unsupported, .. } if pending.request == Request::Problems => {
                self.lsp.asked_problems.failed(&pending.path, language, unsupported)
            }
            LspEvent::Hints { pending, hints } => self.store_hints(&pending.path, &hints),
            LspEvent::Highlights { pending, ranges } => self.store_occurrences(language, pending.id, &ranges),
            LspEvent::Calls { pending, items } => self.calls_event(language, &pending, items),
            LspEvent::Tokens { pending, tokens } => self.store_tokens(&pending.path, &tokens),
            LspEvent::Failed { pending, unsupported, .. } if pending.request == Request::SemanticTokens => {
                self.tokens_failed(&pending.path, language, unsupported)
            }
            LspEvent::Failed { pending, unsupported, .. } if pending.request == Request::InlayHints => self.hints_failed(&pending.path, language, unsupported),
            LspEvent::Failed { pending, unsupported, .. } if pending.request == Request::Highlights => self.occurrences_failed(language, unsupported),
            LspEvent::Locations { pending, locations } if pending.request == Request::Implemented => self.show_implemented(language, &pending, &locations),
            LspEvent::Failed { pending, unsupported: true, .. } if pending.request == Request::PrepareTypes => self.ask_implementations(),
            LspEvent::Failed { pending, message, .. } if crate::calls::is_level(pending.request) => self.calls_failed(pending.id, message),
            LspEvent::Failed { pending, .. } if pending.request == Request::ResolveCompletion => self.import_failed(&pending),
            LspEvent::Message(text) => self.lsp.log(format!("[{language}] {text}")),
            LspEvent::Failed { pending, .. } if self.hover_answered(&pending, None) => {}
            LspEvent::Failed { pending, .. } if self.rename_answered(&pending, &[]) => {}
            LspEvent::Edits { pending, files } if pending.request == Request::RenameFiles => {
                self.rename_answered(&pending, &files);
            }
            LspEvent::Failed { message, .. } => self.set_status(message),
            other => self.assist_event(other),
        }
    }

    /// Saves a tab; with `format_on_save` and a ready language server the
    /// file is reformatted first and saved when the edits arrive.
    pub fn save_formatted(&mut self, index: usize) -> Result<(), crate::IdeError> {
        let document = self.editors.document(index).ok_or(crate::IdeError::NoActiveEditor)?;
        let settings = document.settings.clone();
        let ready = document.language.as_deref().is_some_and(|language| self.lsp.is_ready(language));
        let path = document.path.clone().filter(|_| settings.format_on_save && ready);
        let params = path.as_ref().map(|path| aide_lsp::formatting(path, settings.indent_width, settings.indent_style == aide_workspace::IndentStyle::Spaces));

        match params.and_then(|params| self.lsp_request(index, Request::Formatting, params, false)) {
            Some(key) => {
                self.lsp.save_after.insert(key);
                Ok(())
            }
            None => self.save_tab(index),
        }
    }

    pub(crate) fn store_diagnostics(&mut self, language: &str, path: &str, items: &[Diagnostic]) {
        let rope = self.editors.find_path(path).and_then(|index| self.editors.document(index)).map(|document| document.rope().clone());
        let problems = items.iter().map(|item| to_problem(path, item, rope.as_ref(), language)).collect();
        self.lsp.diagnostics.insert(path.to_string(), problems);
        self.lsp.raw_diagnostics.insert(path.to_string(), items.to_vec());
        self.lsp.diagnostics_generation += 1;
    }

    /// Rope of a file when it is open in a tab.
    pub(crate) fn rope_of(&self, path: &str) -> Option<&Rope> {
        self.editors.find_path(path).and_then(|index| self.editors.document(index)).map(|document| document.rope())
    }

    pub(crate) fn location_of(&self, location: &LspLocation) -> Location {
        to_location(&location.path, location.range.start, self.rope_of(&location.path))
    }

    /// Applies edits (in current-text offsets) to a tab as one undo step,
    /// carrying the carets along. Returns the new buffer version.
    pub(crate) fn apply_edits_to_tab(&mut self, index: usize, edits: Vec<Edit>) -> Result<u64, crate::IdeError> {
        let transaction = Transaction::new(edits).map_err(crate::IdeError::other)?;
        let version =
            self.editors.edit_with(index, |document, view| apply_transaction(document, view, &transaction)).ok_or(crate::IdeError::NoActiveEditor)??;
        self.request_redraw();
        Ok(version)
    }

    /// Applies server edits to one file, opening it in a tab if needed.
    /// Returns the number of edits applied.
    pub(crate) fn apply_file_edits(&mut self, file: &FileEdits) -> Result<usize, crate::IdeError> {
        let (active, split) = (self.editors.active, self.editors.split);
        let index = self.open_file(&file.path)?;
        self.editors.active = active.or(Some(index));
        self.editors.split = split;
        let rope = self.editors.document(index).ok_or(crate::IdeError::NoActiveEditor)?.rope().clone();
        let edits: Vec<Edit> = file
            .edits
            .iter()
            .map(|edit| Edit::new(edit.range.start.to_offset(&rope), edit.range.end.to_offset(&rope), edit.text.replace("\r\n", "\n")))
            .collect();
        let count = edits.len();
        self.apply_edits_to_tab(index, edits)?;
        Ok(count)
    }
}

/// Applies a transaction as one undo step, carrying the view's carets
/// along. Returns the new buffer version.
fn apply_transaction(document: &mut aide_editor::Document, view: &mut aide_editor::View, transaction: &Transaction) -> Result<u64, crate::IdeError> {
    document.break_undo_group();
    let after = view.selections.map_through(transaction, usize::MAX);
    let selections = EditSelections { before: view.selections.clone(), after: after.clone() };
    let known = document.pending_changes().len();
    document.edit(transaction, selections).map_err(crate::IdeError::other)?;
    view.follow(&document.pending_changes()[known..]);
    document.break_undo_group();
    view.selections = after.clamped(document.rope().len_chars());
    Ok(document.buffer().version())
}
