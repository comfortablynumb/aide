use crate::ide::{Focus, Ide};
use crate::popup::{rank_commands, Popup, PopupAction, PopupItem, PopupMode};
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolSpec};
use serde::{Deserialize, Serialize};

const FILE_LIMIT: usize = 40;
const COMMAND_LIMIT: usize = 40;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("search", "Search Everywhere, file and action lookup, and text search.");

    for (name, title, mode) in [
        ("search.everywhere", "Search Everywhere", PopupMode::All),
        ("search.files", "Go to File", PopupMode::Files),
        ("search.actions", "Find Action", PopupMode::Actions),
    ] {
        let description = format!("Opens the {title} popup in the window.");
        registry.add(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| {
            open_popup(ide, mode);
            Ok(())
        });
    }

    let fuzzy = ToolSpec::new("search.fuzzy_files", Level::Read, "Fuzzy-matches workspace file paths, best match first.");
    registry.add(fuzzy, |ide: &mut Ide, args: FuzzyArgs| Ok(fuzzy_files(ide, &args.query, args.limit.unwrap_or(20))));
    let everywhere = ToolSpec::new("search.search_everywhere", Level::Read, "Returns what Search Everywhere would list for a query: files and actions.");
    registry.add(everywhere, |ide: &mut Ide, args: FuzzyArgs| {
        let items = popup_items(ide, PopupMode::All, &args.query);
        Ok(items.into_iter().take(args.limit.unwrap_or(20)).map(Found::from).collect::<Vec<_>>())
    });
}

#[derive(Deserialize, JsonSchema)]
struct FuzzyArgs {
    /// Text to match; characters must appear in order.
    query: String,
    /// Maximum number of results (default 20).
    limit: Option<usize>,
}

#[derive(Serialize)]
struct Found {
    label: String,
    detail: String,
    kind: &'static str,
    target: String,
}

impl From<PopupItem> for Found {
    fn from(item: PopupItem) -> Self {
        let (kind, target) = match item.action {
            PopupAction::OpenFile(path) => ("file", path),
            PopupAction::RunCommand(id) => ("action", id),
            PopupAction::RunConfig(name) => ("run-configuration", name),
            PopupAction::Jump(location) => ("location", format!("{}:{}:{}", location.path, location.line, location.column)),
            PopupAction::QuickFix(index) => ("quick-fix", index.to_string()),
            PopupAction::OpenProject(path) => ("project", path),
            PopupAction::DebugOffer(accept) => ("debug-offer", accept.to_string()),
            PopupAction::InstallTool(name) => ("install", name),
            PopupAction::Thread(id) => ("thread", id.to_string()),
            PopupAction::Clip(index) => ("clip", index.to_string()),
            PopupAction::DropData(index) => ("data breakpoint", index.to_string()),
            PopupAction::Attach(pid) => ("process", pid.to_string()),
            PopupAction::Agent(id) => ("agent", id),
            PopupAction::Ask(_, question) => ("question", question),
            PopupAction::Snippet(name) => ("snippet", name),
            PopupAction::Surround(name) => ("surround", name),
            PopupAction::Version(stored) => ("version", stored),
            PopupAction::Git(_, value) => ("git", value),
            PopupAction::Compare(path) => ("compare", path),
        };
        Self { label: item.label, detail: item.detail, kind, target }
    }
}

fn fuzzy_files(ide: &Ide, query: &str, limit: usize) -> Vec<String> {
    match &ide.workspace {
        Some(workspace) => workspace.index.fuzzy_files(query, limit).into_iter().map(|found| found.path).collect(),
        None => Vec::new(),
    }
}

/// Opens the popup in `mode` and fills it for an empty query.
pub(crate) fn open_popup(ide: &mut Ide, mode: PopupMode) {
    let mut popup = Popup::new(mode);
    popup.items = popup_items(ide, mode, "");
    ide.popup = Some(popup);
    ide.focus = Focus::Popup;
    ide.request_redraw();
}

/// Recomputes the popup rows after the query changed.
pub(crate) fn refresh_popup(ide: &mut Ide) {
    let Some((mode, query)) = ide.popup.as_ref().map(|popup| (popup.mode, popup.query.to_string())) else {
        return;
    };

    if matches!(mode, PopupMode::All | PopupMode::WorkspaceSymbols) {
        ide.request_workspace_symbols(&query);
    }

    refill_popup(ide);
}

/// Recomputes the popup rows for the current query.
pub(crate) fn refill_popup(ide: &mut Ide) {
    let Some((mode, query)) = ide.popup.as_ref().map(|popup| (popup.mode, popup.query.to_string())) else {
        return;
    };
    let items = popup_items(ide, mode, &query);

    if let Some(popup) = &mut ide.popup {
        popup.items = items;
        popup.selected = 0;
    }

    ide.request_redraw();
}

fn popup_items(ide: &Ide, mode: PopupMode, query: &str) -> Vec<PopupItem> {
    let mut items = Vec::new();

    match mode {
        PopupMode::Configs => return config_items(ide, query),
        PopupMode::OpenProject => return ide.project_items(query),
        PopupMode::RecentFiles => return ide.recent_file_items(query),
        PopupMode::DebugOffer => return ide.debug_offer_items(),
        PopupMode::ServerOffer => return ide.server_offer_items(query),
        PopupMode::Threads => return ide.thread_items(query),
        PopupMode::Attach => return ide.process_items(query),
        PopupMode::Agents => return ide.agent_items(query),
        PopupMode::AskAgent(subject) => return ide.ask_items(subject, query),
        PopupMode::Breakpoints => return ide.breakpoint_items(query),
        PopupMode::Git(_) => return ide.git_pick_items(query),
        PopupMode::LocalHistory => return ide.local_history_items(query),
        PopupMode::Compare => return ide.compare_items(query),
        PopupMode::Crumbs => return ide.crumb_items(query),
        PopupMode::Clips => return ide.clip_items(query),
        PopupMode::Snippets => return ide.snippet_items(query),
        PopupMode::Surround => return ide.surround_items(query),
        PopupMode::Bookmarks => return ide.bookmark_items(query),
        PopupMode::Symbols => return ide.symbol_items(query),
        PopupMode::QuickFix => return ide.quick_fix_items(query),
        PopupMode::WorkspaceSymbols => return ide.workspace_symbol_items(query),
        mode if mode.is_prompt() => return Vec::new(),
        _ => {}
    }

    if mode != PopupMode::Actions {
        items.extend(file_items(ide, query));
    }

    if mode == PopupMode::All {
        items.extend(ide.workspace_symbol_items(query));
    }

    if mode != PopupMode::Files {
        items.extend(rank_commands(query, &command_entries(ide), COMMAND_LIMIT));
    }

    items
}

fn config_items(ide: &Ide, query: &str) -> Vec<PopupItem> {
    let mut scored: Vec<(i32, PopupItem)> = ide
        .run
        .configs
        .iter()
        .filter_map(|config| {
            let score = aide_workspace::fuzzy_score(query, &config.name)?.score;
            let detail = config.steps.last().map(|step| step.display()).unwrap_or_default();
            Some((score, PopupItem { label: config.name.clone(), detail, action: PopupAction::RunConfig(config.name.clone()) }))
        })
        .collect();

    if !query.is_empty() {
        scored.sort_by_key(|(score, _)| -score);
    }

    // The chooser ends with the ways to make configurations of one's own.
    let manage = [("Edit Run Configurations...", "run.edit_configurations"), ("Add Run Configuration from a Command Line...", "run.add_configuration_prompt")];
    let manage = manage.into_iter().filter(|(label, _)| aide_workspace::fuzzy_score(query, label).is_some());
    let manage = manage.map(|(label, command)| PopupItem {
        label: label.to_string(),
        detail: ".aide/run.toml".to_string(),
        action: PopupAction::RunCommand(command.to_string()),
    });
    scored.into_iter().map(|(_, item)| item).chain(manage).collect()
}

fn file_items(ide: &Ide, query: &str) -> Vec<PopupItem> {
    let Some(workspace) = &ide.workspace else {
        return Vec::new();
    };

    workspace
        .index
        .fuzzy_files(query, FILE_LIMIT)
        .into_iter()
        .map(|found| PopupItem {
            label: aide_workspace::file_name_of(&found.path).to_string(),
            detail: found.relative.clone(),
            action: PopupAction::OpenFile(found.path),
        })
        .collect()
}

fn command_entries(ide: &Ide) -> Vec<(String, String, String)> {
    ide.registry
        .commands()
        .map(|info| {
            let keys = ide.shown_keys(&info.name).unwrap_or_default();
            (info.title.clone().unwrap_or_default(), keys, info.name.clone())
        })
        .chain(ide.plugins.commands())
        .collect()
}
