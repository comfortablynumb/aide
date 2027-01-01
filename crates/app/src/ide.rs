use crate::error::IdeError;
use crate::languages::Languages;
use crate::metrics::Metrics;
use crate::popup::Popup;

use crate::agent::AgentState;
use crate::debug::DebugState;
use crate::find::FindState;
use crate::lsp::LspState;
use crate::plugins::PluginState;
use crate::run::RunState;
use crate::save::cleanup_edits;
use crate::services::Services;
use crate::tabs::Editors;
use crate::target::Target;
use crate::tree::ProjectTree;
use aide_editor::{apply_action, Document, DocumentConfig, EditorAction};
use aide_tools::{Outcome, Registry, ToolError, Waiter};
use aide_ui::{DockLayout, DockRects, FixedMeasurer, Keymap, Point, Rect, Scene, Stroke, TextMeasurer, Theme};
use aide_workspace::{normalize_path, parse_editorconfig, FileIndex, SettingsFile, SettingsLayers};
use serde_json::Value;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

/// Which part of the window receives keyboard input.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Editor,
    Tree,
    Popup,
    /// A list-style tool window, by id.
    Panel(String),
}

/// The open folder and its file index.
pub struct Workspace {
    pub root: String,
    pub index: FileIndex,
}

/// Keyboard and mouse state that spans several events.
#[derive(Default)]
pub struct InputState {
    pub pending_strokes: Vec<Stroke>,
    /// The user's own shortcuts (command to keys), from `keymap.toml`.
    pub shortcuts: std::collections::BTreeMap<String, String>,
    pub last_shift_tap_ms: Option<u64>,
    pub dragging: Option<Target>,
    /// The text field the mouse button is held in.
    pub(crate) field: Option<crate::fields::FieldPress>,
    /// Where in the thumb of the scroll bar it was taken hold of.
    pub(crate) grab: f32,
    /// How much larger the code is than the settings say.
    pub(crate) zoom: f32,
    pub(crate) drag_scrolled_ms: u64,
    /// The mouse is over text that can be selected.
    pub(crate) over_text: bool,
    pub(crate) link: crate::links::LinkState,
    /// What the mouse rests on in the editor.
    pub(crate) hover: crate::mouse_hover::MouseHover,
    /// What the held mouse button drags along.
    pub(crate) carry: Option<crate::drag::Carry>,
    /// Focus at the previous tick, to notice the keyboard leaving a tool window.
    pub(crate) last_focus: Focus,
    /// Where a rectangle of text begins that the mouse is selecting.
    pub(crate) corner: Option<aide_editor::Corner>,
    /// Text being composed with a dead key or an input method.
    pub(crate) composing: String,
    /// Where the mouse is, and the widget under it (shown highlighted).
    pub pointer: Option<Point>,
    pub hot: Option<Target>,
    /// The control the mouse button is held on (shown pressed).
    pub pressed: Option<Target>,
    /// When the mouse came to rest on `hot`, and whether its tooltip shows.
    pub hot_since: u64,
    pub tip_shown: bool,
}

/// Rectangles remembered from the last layout pass, for hit-testing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Geometry {
    pub dock: DockRects,
    /// Text area of the active editor (right of the gutter).
    pub editor_text: Rect,
    /// The active editor pane, gutter and scrollbar included.
    pub editor_area: Rect,
    /// The second pane of a split editor.
    pub other: Option<OtherPane>,
    /// The bar over everything while the folder is not trusted.
    pub trust_bar: Option<Rect>,
    /// The bar that asks what to do with a file changed outside AIDE.
    pub disk_bar: Option<Rect>,
    /// The minimap of the active editor, when it is shown.
    pub minimap: Option<Rect>,
    /// The bar over a file with merge conflicts.
    pub conflict_bar: Option<Rect>,
    /// The bar with the path of the file and the blocks around the caret.
    pub crumbs: Option<Rect>,
    /// The rendered view of a Markdown file.
    pub markdown: Option<Rect>,
}

/// Where the editor pane without keyboard focus is.
#[derive(Debug, Clone, Copy)]
pub struct OtherPane {
    pub area: Rect,
    pub text: Rect,
}

/// Scroll and selection of a list-style tool window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PanelState {
    pub scroll: usize,
    pub selected: Option<usize>,
    /// The other end of the selected rows, when there are several.
    pub anchor: Option<usize>,
    /// The user scrolled away from the end; stop following new output.
    pub detached: bool,
}

/// Entry points in the lines shown of one document version.
#[derive(Debug, Clone, Default)]
pub struct EntryCache {
    /// Document, version of its syntax tree, lines shown.
    pub key: Option<(crate::tabs::DocId, u64, std::ops::Range<usize>)>,
    pub items: Vec<aide_lang::EntryPoint>,
}

/// Receives the result of a tool call.
pub type Reply = Box<dyn FnOnce(Result<Value, ToolError>)>;

/// A captured frame as PNG bytes, or why it could not be captured.
pub type Capture = Result<Vec<u8>, String>;

/// A tool call still waiting for its result.
pub struct PendingCall {
    pub waiter: Waiter<Ide>,
    pub deadline_ms: u64,
    pub reply: Option<Reply>,
}

/// The whole state of the IDE. Owned by the UI thread; everything else
/// talks to it through tools.
pub struct Ide {
    pub services: Services,
    pub theme: Theme,
    pub keymap: Keymap,
    pub languages: Languages,
    pub settings: SettingsLayers,
    pub workspace: Option<Workspace>,
    pub editors: Editors,
    pub dock: DockLayout,
    pub tree: ProjectTree,
    pub popup: Option<Popup>,
    /// Options of the find prompts, kept between searches.
    pub search: crate::search_form::SearchForm,
    /// The context menu, while one is open.
    pub menu: Option<crate::menu::ContextMenu>,
    /// The Preferences dialog, while it is open.
    pub prefs: Option<crate::prefs::Preferences>,
    /// Where the popup and the dialog were dragged to.
    pub modals: crate::modal::ModalOffsets,
    /// What the operating system is asked for: memory use, file dialogs.
    pub os: crate::status::OsState,
    pub history: crate::history::History,
    pub focus: Focus,
    pub status: String,
    pub size: Point,
    pub metrics: Metrics,
    pub geometry: Geometry,
    pub panels: BTreeMap<String, PanelState>,
    pub run: RunState,
    pub lsp: LspState,
    pub debug: DebugState,
    pub plugins: PluginState,
    pub agent: AgentState,
    pub find: FindState,
    pub vcs: crate::vcs::VcsState,
    pub hints: crate::hints::HintState,
    pub lens: crate::lens::LensState,
    pub coverage: crate::coverage::CoverageState,
    pub profile: crate::profile::ProfileState,
    pub semantic: crate::semantic::SemanticState,
    pub problem_filter: crate::problems::ProblemFilter,
    pub terminal: crate::terminal::TerminalState,
    /// Wakes the UI thread from worker threads.
    pub waker: Arc<dyn Fn() + Send + Sync>,
    /// Run markers of the active document, refreshed while laying out.
    pub entries: EntryCache,
    pub measurer: Rc<dyn TextMeasurer>,
    pub scene: Scene<Target>,
    pub input: InputState,
    pub pending: Vec<PendingCall>,
    pub(crate) registry: Rc<Registry<Ide>>,
    pub(crate) screenshot_waiters: Vec<Box<dyn FnOnce(Capture)>>,
    pub(crate) dirty: bool,
    exit: bool,
}

/// Every tool window in its place, with the Project tree showing.
fn default_dock() -> DockLayout {
    let mut dock = DockLayout::default();
    crate::session::register_tool_windows(&mut dock);
    dock.show("project");
    dock
}

impl Ide {
    pub fn new(services: Services) -> Self {
        Self {
            services: crate::clips::remembering(services),
            theme: Theme::dark(),
            keymap: crate::keymaps::load(crate::keymaps::PRESETS[0]),
            languages: Languages::builtin(),
            settings: SettingsLayers::default(),
            workspace: None,
            editors: Editors::default(),
            dock: default_dock(),
            tree: ProjectTree::default(),
            popup: None,
            search: Default::default(),
            menu: None,
            prefs: None,
            modals: Default::default(),
            os: Default::default(),
            history: Default::default(),
            focus: Focus::Editor,
            status: "Ready".to_string(),
            size: Point::new(1280.0, 800.0),
            metrics: Metrics::new(14.0, &FixedMeasurer),
            geometry: Geometry::default(),
            panels: BTreeMap::new(),
            run: RunState::default(),
            lsp: LspState::default(),
            debug: DebugState::default(),
            plugins: PluginState::default(),
            agent: AgentState::default(),
            find: FindState::default(),
            vcs: Default::default(),
            hints: Default::default(),
            lens: Default::default(),
            coverage: Default::default(),
            profile: Default::default(),
            semantic: Default::default(),
            problem_filter: Default::default(),
            terminal: Default::default(),
            waker: Arc::new(|| {}),
            entries: EntryCache::default(),
            measurer: Rc::new(FixedMeasurer),
            scene: Scene::default(),
            input: InputState::default(),
            pending: Vec::new(),
            registry: Rc::new(crate::commands::build_registry()),
            screenshot_waiters: Vec::new(),
            dirty: true,
            exit: false,
        }
    }

    pub fn registry(&self) -> Rc<Registry<Ide>> {
        self.registry.clone()
    }

    pub fn request_redraw(&mut self) {
        self.dirty = true;
    }

    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Ends the program; [`Ide::request_exit`] asks first.
    pub(crate) fn exit_now(&mut self) {
        self.exit = true;
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    pub fn set_status(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.dirty = true;
    }

    /// Tells the user on the splash window, while there is one, what is
    /// being loaded.
    pub(crate) fn say_loading(&self, note: &str) {
        if let Some(say) = &self.os.loading {
            say(note);
        }
    }

    /// Opens a folder as the workspace: scans it and loads its settings.
    pub fn open_folder(&mut self, root: &str) -> Result<(), IdeError> {
        let root = self.services.fs.absolute(root);
        self.services.fs.stat(&root)?;
        let name = aide_workspace::file_name_of(&root).to_string();
        self.say_loading(&format!("Reading the files of {name}\u{2026}"));
        let entries = self.services.scanner.scan(&root);
        let index = FileIndex::new(&root, &entries);
        self.settings.editorconfig = self.services.fs.read_to_string(&format!("{root}/.editorconfig")).ok().map(|text| parse_editorconfig(&text));
        self.settings.project = self.load_settings_file(&format!("{root}/.aide/settings.toml"));
        self.load_user_settings();
        self.set_status(format!("Opened {root} ({} files)", index.files().count()));
        self.review_trust(&root);
        self.remember_project(&root);
        self.workspace = Some(Workspace { root, index });
        self.editors.snippets = Default::default();
        self.tree = ProjectTree::default();
        self.os.tree_watch = Default::default();
        self.say_loading(&format!("Preparing {name}\u{2026}"));
        self.load_plugins();
        self.discover_run_configs();
        self.load_breakpoints();
        self.say_loading("Opening your files\u{2026}");
        self.load_session();
        self.vcs_refresh();
        self.join_taskbar();
        self.restore_unsaved();
        Ok(())
    }

    /// Loads `<user dir>/settings.toml` and applies the chosen keymap.
    pub fn load_user_settings(&mut self) {
        if let Some(dir) = self.services.user_dir.clone() {
            self.settings.user = self.load_settings_file(&format!("{dir}/settings.toml"));
        }

        self.load_shortcuts();
        self.reload_keymap();
        self.apply_appearance();
    }

    /// Reads the settings of the user and the project again.
    pub(crate) fn reload_settings(&mut self) {
        if let Some(root) = self.workspace.as_ref().map(|workspace| workspace.root.clone()) {
            self.settings.project = self.load_settings_file(&format!("{root}/.aide/settings.toml"));
        }

        self.load_user_settings();

        // They can give the files of an extension a language.
        for index in self.editors.document_tabs() {
            let path = self.editors.document(index).and_then(|document| document.path.clone());
            let name = path.and_then(|path| self.language_name(&path));

            if let Some((document, _)) = self.editors.pair_mut(index) {
                document.set_language(name);
            }
        }
    }

    /// Settings that were saved in a tab apply at once.
    fn settings_saved(&mut self, path: &str) {
        let user = self.services.user_dir.as_ref().map(|dir| format!("{dir}/settings.toml"));
        let project = self.workspace.as_ref().map(|workspace| format!("{}/.aide/settings.toml", workspace.root));

        if ![user, project].iter().flatten().any(|file| file == path) {
            return;
        }

        // While there is a mistake in them, the ones from before stay.
        let text = self.services.fs.read_to_string(path).unwrap_or_default();

        if let Err(error) = SettingsFile::parse(&text, path) {
            return self.set_status(error.to_string());
        }

        let servers = |ide: &Self| (ide.settings.project.servers.clone(), ide.settings.user.servers.clone());
        let before = servers(self);
        self.reload_settings();

        if before != servers(self) {
            self.restart_language_servers();
        }
    }

    /// Switches the keymap preset and remembers it in the user settings.
    pub fn set_keymap(&mut self, name: &str) -> Result<(), String> {
        if !crate::keymaps::PRESETS.contains(&name) {
            return Err(format!("unknown keymap `{name}`; choose one of {}", crate::keymaps::PRESETS.join(", ")));
        }

        self.settings.user.keymap = Some(name.to_string());
        self.reload_keymap();
        self.set_status(format!("Keymap: {name}"));
        self.save_user_settings()
    }

    /// Writes the user settings to `<user dir>/settings.toml`.
    pub fn save_user_settings(&mut self) -> Result<(), String> {
        let dir = self.services.user_dir.clone().ok_or("no user directory is available")?;
        self.services.fs.create_dir_all(&dir).map_err(|error| error.to_string())?;
        self.services.fs.write(&format!("{dir}/settings.toml"), self.settings.user.to_toml().as_bytes()).map_err(|error| error.to_string())
    }

    fn load_settings_file(&mut self, path: &str) -> SettingsFile {
        let Ok(text) = self.services.fs.read_to_string(path) else {
            return SettingsFile::default();
        };

        match SettingsFile::parse(&text, path) {
            Ok(file) => file,
            Err(error) => {
                self.set_status(error.to_string());
                SettingsFile::default()
            }
        }
    }

    /// The language of a file, by its name and the project around it.
    pub(crate) fn language_of(&self, path: &str) -> Option<&aide_workspace::LanguageConfig> {
        self.languages.config_in(path, self.workspace.as_ref().map(|workspace| &workspace.index))
    }

    /// The name of that language, or the one the settings give the file.
    fn language_name(&self, path: &str) -> Option<String> {
        self.settings.language_of(path).or_else(|| self.language_of(path).map(|config| config.name())).map(str::to_string)
    }

    /// Opens `path` in a tab, or activates the tab that already shows it.
    pub fn open_file(&mut self, path: &str) -> Result<usize, IdeError> {
        let path = normalize_path(path);

        if let Some(index) = self.editors.find_path(&path) {
            self.editors.activate(index);
            self.editors.keep_tab(index);
            self.after_tab_change();
            return Ok(index);
        }

        let picture = crate::pictures::is_picture(&path);
        let (text, encoding) = if picture { self.services.fs.stat(&path).map(|_| Default::default())? } else { self.read_file(&path)? };
        let language = self.language_of(&path);
        let settings = self.settings.resolve(&path, language);
        let grammar = language.and_then(|config| self.languages.grammar(config.name()));
        let name = self.language_name(&path);
        let config = DocumentConfig { path: Some(path), language: name, settings, grammar };
        let dialect = self.sql_dialect_of(config.path.as_deref().unwrap_or_default());
        let mut document = if picture { Document::of_picture(config) } else { Document::new(&text, config) };
        document.set_sql_dialect(dialect);
        document.encoding = encoding;
        self.detect_indentation(&mut document, &text);
        let index = self.editors.open(document);
        self.stamp_tab(index);
        self.lsp_open(index);
        self.after_tab_change();
        Ok(index)
    }

    fn after_tab_change(&mut self) {
        self.focus = Focus::Editor;
        self.dismiss_assist();
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone());
        let path = self.editors.active_document().and_then(|doc| doc.path.clone());

        if let (Some(root), Some(path)) = (root, path) {
            self.tree.reveal(&path, &root);
        }

        self.dirty = true;
    }

    /// Shows the active file in a second pane on the right and focuses it.
    pub fn split_right(&mut self) {
        if self.editors.split_right() {
            self.after_tab_change();
        } else {
            self.set_status("Open a file to split, or unsplit first");
        }
    }

    /// Moves keyboard focus to the other pane of a split editor.
    pub fn focus_other_pane(&mut self) {
        self.editors.focus_other_pane();
        self.after_tab_change();
        self.layout_panes();
    }

    /// Closes the second pane. A tab that only existed to show a file a
    /// second time is closed with it.
    pub fn unsplit(&mut self) {
        let Some(split) = self.editors.split.take() else {
            return;
        };
        let twin = self.editors.active.filter(|active| self.editors.shares_document(*active));

        if let Some(active) = twin {
            let other = if split.other > active { split.other - 1 } else { split.other };
            self.close_tab(active);
            self.editors.activate(other);
        }

        self.after_tab_change();
    }

    /// Runs an editing command on the active editor.
    pub fn edit(&mut self, action: EditorAction) -> bool {
        if action == EditorAction::CollapseSelections {
            self.find.marks = None;
        }

        let started = self.timer();
        let changed = self.editors.active.and_then(|index| self.editors.edit_with(index, |document, view| apply_action(document, view, action)));
        self.timed("edit", started);
        self.dirty = true;
        changed.unwrap_or(false)
    }

    /// Saves a tab after applying whitespace clean-up from its settings.
    pub fn save_tab(&mut self, index: usize) -> Result<(), IdeError> {
        let document = self.editors.document(index).ok_or(IdeError::NoActiveEditor)?;
        let path = document.path.clone().ok_or_else(|| IdeError::other("the buffer has no file name"))?;
        let edits = cleanup_edits(document.rope(), &document.settings);

        if !edits.is_empty() {
            self.apply_edits_to_tab(index, edits)?;
        }

        self.write_document(index, &path)
    }

    /// Saves a tab as it is, without the clean-up.
    pub(crate) fn store_tab(&mut self, index: usize) -> Result<(), IdeError> {
        let path = self.editors.document(index).and_then(|document| document.path.clone()).ok_or(IdeError::NoActiveEditor)?;
        self.write_document(index, &path)
    }

    fn write_document(&mut self, index: usize, path: &str) -> Result<(), IdeError> {
        let language = self.editors.document(index).and_then(|document| document.language.clone());
        self.keep_saved(index, path);
        let note = self.write_tab(index, path)?.unwrap_or_default();

        if let Some((document, _)) = self.editors.pair_mut(index) {
            document.mark_saved();
        }

        self.lsp_sync();
        self.lsp_saved(path, language.as_deref());
        self.check_saved(path);
        self.set_status(format!("Saved {path}{note}"));
        self.save_breakpoints();
        self.custom_configs_saved(path);
        self.build_file_saved(path);
        self.settings_saved(path);

        // What can be run may be different now.
        if aide_workspace::is_project_marker(path) {
            self.os.tree_watch.look_soon();
        }

        self.snippets_saved(path);
        self.vcs_refresh();
        Ok(())
    }

    pub fn close_tab(&mut self, index: usize) {
        let closing = self.editors.document(index).map(|document| (document.path.clone(), document.language.clone()));

        if let Some((Some(path), language)) = closing.filter(|_| !self.editors.shares_document(index)) {
            self.lsp_closed(&path, language.as_deref());
        }

        self.dismiss_assist();
        self.leave_tab(index);
        self.editors.close(index);
        self.dirty = true;
    }

    /// Runs a registered tool or command by its qualified name. Tools that
    /// wait are parked and polled by [`Ide::tick`].
    pub fn run_command(&mut self, name: &str, arguments: Value) -> Result<Value, ToolError> {
        let registry = self.registry.clone();
        self.dirty = true;
        self.note_command(name, &arguments);

        if !self.agent_may(name) {
            return Err(ToolError::failed(format!("`{name}` is above the level of tools this agent may use")));
        }

        if let Some(result) = self.run_plugin_command(name) {
            return result.map(|()| Value::Null).map_err(ToolError::failed);
        }

        match registry.call(self, name, arguments)? {
            Outcome::Done(value) => Ok(value),
            Outcome::Wait(waiter) => {
                self.park(waiter, None);
                Ok(Value::Null)
            }
        }
    }

    /// Runs a tool for an agent; `reply` gets the result, possibly later.
    pub fn call_tool(&mut self, name: &str, arguments: Value, reply: Reply) {
        let registry = self.registry.clone();
        self.dirty = true;
        self.note_use();
        // Agents read and act on exact syntax, whatever was typed last.
        self.settle_syntax();
        let started = self.timer();
        let outcome = registry.call(self, name, arguments);
        self.timed(&format!("tool.{name}"), started);

        match outcome {
            Ok(Outcome::Done(value)) => reply(Ok(value)),
            Ok(Outcome::Wait(waiter)) => self.park(waiter, Some(reply)),
            Err(error) => reply(Err(error)),
        }
    }

    /// Parks a waiting tool call; `reply` receives its eventual result.
    pub fn park(&mut self, waiter: Waiter<Ide>, reply: Option<Reply>) {
        let deadline_ms = self.services.clock.now_ms() + crate::WAIT_TIMEOUT_MS;
        self.pending.push(PendingCall { waiter, deadline_ms, reply });
    }

    /// Takes in what the workers reported and does the periodic chores.
    fn drain_workers(&mut self) {
        let mut laps = self.laps();
        self.drain_run_events();
        laps.lap("tick.run");
        self.drain_lsp_events();
        self.drain_refactor();
        self.drain_checks();
        laps.lap("tick.lsp_events");
        self.drain_debug_events();
        self.drain_agents();
        self.watch_disk();
        self.drain_find_results();
        laps.lap("tick.debug_agent_find");
        self.drain_vcs();
        self.drain_compare();
        self.drain_pictures();
        self.drain_shots();
        self.overview_tick();
        laps.lap("tick.vcs");
        self.drain_panels();
        laps.lap("tick.panels");
        self.lsp_sync();
        self.tokens_tick();
        self.occurrences_tick();
        self.lens_tick();
        laps.lap("tick.lsp_sync");
        self.syntax_tick();
        self.recovery_tick();
        self.file_moves_tick();
        self.editors.keep_edited();
        self.editors.drop_stale_twins();
        self.editors.clamp_views();
        laps.lap("tick.syntax");
        self.tooltip_tick();
        self.debug_hover_tick();
        self.hover_tick();
        laps.lap("tick.hover");
        self.rest_tick();
        laps.lap("tick.rest");
        self.memory_tick();
        self.drain_fonts();
        self.updates_tick();
        laps.lap("tick.status");
        self.record_laps(laps);
    }

    /// What the tool windows and dialogs wait for.
    fn drain_panels(&mut self) {
        self.apply_auto_hide();
        self.drain_coverage();
        self.drain_pastes();
        self.drain_profiles();
        self.drain_terminal();
        self.drain_shells();
        self.drain_picks();
    }

    /// Called on every wake of the UI thread: takes in what came from
    /// outside, and polls the parked tool calls.
    pub fn tick(&mut self) {
        let started = self.timer();
        self.drain_workers();
        self.watch_quit();
        self.trust_tick();
        self.news_tick();
        self.note_active_file();
        self.drag_scroll();
        let now = self.services.clock.now_ms();
        let mut still_waiting = Vec::new();

        for mut call in std::mem::take(&mut self.pending) {
            let result = match (call.waiter)(self) {
                Some(result) => Some(result),
                None if now >= call.deadline_ms => Some(Err(ToolError::Timeout("the tool did not finish in time".into()))),
                None => None,
            };

            match (result, call.reply.take()) {
                (Some(result), Some(reply)) => reply(result),
                (Some(_), None) => {}
                (None, reply) => {
                    call.reply = reply;
                    still_waiting.push(call);
                }
            }
        }

        still_waiting.append(&mut self.pending);
        self.pending = still_waiting;
        self.timed("tick", started);
    }
}

impl Drop for Ide {
    fn drop(&mut self) {
        self.shutdown();
    }
}
