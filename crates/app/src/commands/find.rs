use crate::find::{Query, DEFAULT_LIMIT};
use crate::ide::Ide;
use crate::popup::{Popup, PopupMode};
use crate::text_field::TextField;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::json;

const SEARCH_TIMEOUT_MS: u64 = 60_000;

#[derive(Deserialize, JsonSchema)]
struct FindArgs {
    #[serde(flatten)]
    query: Query,
    /// Search backwards (default false).
    #[serde(default)]
    backward: bool,
}

#[derive(Deserialize, JsonSchema)]
struct FilesArgs {
    #[serde(flatten)]
    query: Query,
    /// Only files whose project-relative path matches a list such as `*.rs, toml, !docs/*`: a bare word is an extension, `!` excludes.
    glob: Option<String>,
    /// Only files below this folder (absolute, or relative to the project).
    folder: Option<String>,
    /// Maximum number of matches (default 500).
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct KeymapArgs {
    /// `default`, `vscode` or `emacs`.
    name: String,
}

/// Opens a one-line prompt, pre-filled with the selected text.
fn prompt(ide: &mut Ide, mode: PopupMode) {
    let mut popup = Popup::new(mode);
    let pair = ide.editors.active_document().zip(ide.editors.active_view());
    let selected = pair.map(|(document, view)| document.rope().slice(view.selections.primary().start()..view.selections.primary().end()).to_string());
    let seed = selected.filter(|text| !text.is_empty() && !text.contains('\n') && mode != PopupMode::GoToLine);
    // Without a selection the last search is offered; typing replaces it.
    let last = ide.find.last.as_ref().filter(|_| mode.has_search_options()).map(|query| query.text.clone());
    popup.query = TextField::selected(seed.or(last).unwrap_or_default());
    ide.search.replacement.select_all();
    ide.popup = Some(popup);
    ide.focus = crate::ide::Focus::Popup;
    ide.request_redraw();
}

fn register_commands(registry: &mut Registry<Ide>) {
    let prompts = [
        ("search.find", "Find...", PopupMode::Find),
        ("search.replace", "Replace...", PopupMode::Replace),
        ("nav.go_to_line", "Go to Line...", PopupMode::GoToLine),
    ];

    for (name, title, mode) in prompts {
        let spec = ToolSpec::new(name, Level::Edit, format!("Opens the {title} prompt (interactive).")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            prompt(ide, mode);
            Ok(())
        });
    }

    for (name, title, mode) in
        [("search.find_in_path", "Find in Files...", PopupMode::FindInFiles), ("search.replace_in_path", "Replace in Files...", PopupMode::ReplaceInFiles)]
    {
        let spec = ToolSpec::new(name, Level::Edit, format!("Opens the {title} prompt for the whole project (interactive).")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            prompt(ide, mode);
            ide.search.scope = None;
            Ok(())
        });
    }

    for (name, title, forward) in [("search.find_next", "Find Next", true), ("search.find_previous", "Find Previous", false)] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: repeats the last find in the active editor.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| ide.find_again(forward).map_err(ToolError::failed));
    }

    for name in crate::keymaps::PRESETS.iter().copied() {
        let spec = ToolSpec::new(format!("settings.keymap_{name}"), Level::Edit, format!("Switches to the {name} keymap and saves the choice."))
            .command(format!("Keymap: {name}"));
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| ide.set_keymap(name).map_err(ToolError::failed));
    }
}

/// Waits until a search after number `finished` ends, then answers.
fn wait_for_search(ide: &Ide, finished: u64, answer: impl Fn(&mut Ide) -> Result<serde_json::Value, ToolError> + 'static) -> Outcome<Ide> {
    let deadline = ide.services.clock.now_ms() + SEARCH_TIMEOUT_MS;
    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        if ide.find.finished != finished {
            return Some(answer(ide));
        }

        (ide.services.clock.now_ms() > deadline).then(|| {
            ide.cancel_project_search();
            Ok(json!({ "matches": [], "files": 0, "truncated": false, "timed_out": true }))
        })
    }))
}

#[derive(Deserialize, JsonSchema)]
struct ReplaceFilesArgs {
    #[serde(flatten)]
    query: Query,
    /// What goes in place of each match; `$1` is the first group of a regular expression.
    replacement: String,
    /// Only files whose project-relative path matches a list such as `*.rs, toml, !docs/*`.
    glob: Option<String>,
    /// Only files below this folder (absolute, or relative to the project).
    folder: Option<String>,
}

fn register_replace_in_files(registry: &mut Registry<Ide>) {
    let replace = "Replaces every match in the project's files, without asking, and returns how many. Files open in a tab are edited there and left unsaved; the others are written to disk, which cannot be undone.";
    registry.add_outcome(ToolSpec::new("search.replace_in_files", Level::Edit, replace), |ide: &mut Ide, args: ReplaceFilesArgs| {
        let finished = ide.find.finished;
        let scope = args.folder.as_deref().map(|folder| super::workspace::resolve_path(ide, folder));
        let search = crate::find::FileSearch { query: args.query, mask: args.glob, scope, limit: DEFAULT_LIMIT };
        ide.search_to_replace(&search, (&args.replacement, false)).map_err(ToolError::failed)?;
        Ok(wait_for_search(ide, finished, |ide| ide.replace_found().map(|done| json!(done)).map_err(ToolError::failed)))
    });
    let todos = "Lists the TODO, FIXME, HACK and XXX comments of the project in the Usages tool window.";
    registry.add(ToolSpec::new("search.todos", Level::Edit, todos).command("Show TODO Comments"), |ide: &mut Ide, _: NoArgs| {
        ide.find_todos().map_err(ToolError::failed)
    });
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("settings", "Keymap presets and the settings files in effect.");
    register_commands(registry);
    let find = ToolSpec::new(
        "search.find_in_file",
        Level::Edit,
        "Selects the next match of a text or regular expression in the active editor, wrapping around. Returns whether a match was found.",
    );
    registry.add(find, |ide: &mut Ide, args: FindArgs| ide.find_in_file(&args.query, !args.backward).map_err(ToolError::failed));
    let files = ToolSpec::new(
        "search.find_in_files",
        Level::Read,
        "Searches the text of every project file (unsaved editor text included) and returns the matches with path, line, column and line text.",
    );
    registry.add_outcome(files, |ide: &mut Ide, args: FilesArgs| {
        let finished = ide.find.finished;
        let scope = args.folder.as_deref().map(|folder| super::workspace::resolve_path(ide, folder));
        let search = crate::find::FileSearch { query: args.query, mask: args.glob, scope, limit: args.limit.unwrap_or(DEFAULT_LIMIT) };
        ide.search_project(&search).map_err(ToolError::failed)?;
        Ok(wait_for_search(ide, finished, |ide| {
            let found = &ide.find.results;
            let matches: Vec<_> = found
                .matches
                .iter()
                .map(|usage| json!({ "path": usage.location.path, "line": usage.location.line, "column": usage.location.column, "text": usage.text }))
                .collect();
            Ok(json!({ "matches": matches, "files": found.files, "truncated": found.truncated, "timed_out": false }))
        }))
    });
    register_replace_in_files(registry);
    let keymap = ToolSpec::new("settings.set_keymap", Level::Edit, "Switches the keymap preset and saves the choice in the user settings.");
    registry.add(keymap, |ide: &mut Ide, args: KeymapArgs| ide.set_keymap(&args.name).map_err(ToolError::failed));
    register_shortcuts(registry);
    register_appearance(registry);
    let show = ToolSpec::new("settings.get", Level::Read, "The user and project settings files as loaded, and the active keymap.");
    registry.add(show, |ide: &mut Ide, _: NoArgs| Ok(json!({ "user": ide.settings.user, "project": ide.settings.project })));
}

#[derive(Deserialize, JsonSchema)]
struct ShortcutArgs {
    /// Command id, e.g. `run.build`.
    command: String,
    /// The new shortcut, e.g. `ctrl+alt+b` or `ctrl+k ctrl+b`; empty for none. Omit to restore the preset's.
    keys: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ShortcutsArgs {
    /// Keeps the commands whose title, shortcut or id contains this text.
    filter: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ThemeArgs {
    /// `dark`, `light`, or `system` to follow the operating system.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
struct FontArgs {
    /// A family listed by settings.fonts; omit for the default font.
    family: Option<String>,
}

fn register_appearance(registry: &mut Registry<Ide>) {
    let theme = ToolSpec::new("settings.set_theme", Level::Edit, "Changes the colour theme and saves the choice in the user settings.");
    registry.add(theme, |ide: &mut Ide, args: ThemeArgs| ide.set_theme(&args.name).map_err(ToolError::failed));
    let toggle =
        ToolSpec::new("settings.toggle_theme", Level::Edit, "Goes to the next theme: dark, light, as the system.").command("Switch Theme: Dark, Light, System");
    registry.add(toggle, |ide: &mut Ide, _: NoArgs| ide.step_theme(true).map_err(ToolError::failed));
    let fonts = ToolSpec::new("settings.fonts", Level::Read, "The installed fonts whose characters are all of one width, for settings.set_font.");
    registry.add_outcome(fonts, |ide: &mut Ide, _: NoArgs| {
        ide.look_for_fonts();
        Ok(Outcome::Wait(Box::new(|ide: &mut Ide| ide.font_families().map(|families| Ok(json!(families))))))
    });
    let font = ToolSpec::new("settings.set_font", Level::Edit, "Changes the font of the code and saves the choice; call settings.fonts first.");
    registry.add(font, |ide: &mut Ide, args: FontArgs| ide.set_font(args.family.as_deref()).map_err(ToolError::failed));
}

/// The user's own shortcuts, saved in `keymap.toml` of the user folder.
fn register_shortcuts(registry: &mut Registry<Ide>) {
    let set = "Changes the shortcut of a command and saves it in the user's keymap.toml; it applies on top of every preset. Without `keys` the preset's shortcut returns.";
    registry.add(ToolSpec::new("settings.set_shortcut", Level::Edit, set), |ide: &mut Ide, args: ShortcutArgs| {
        let done = match &args.keys {
            Some(keys) => ide.set_shortcut(&args.command, keys),
            None => ide.reset_shortcut(&args.command),
        };
        done.map_err(ToolError::failed)
    });
    let snippets = "Opens the user's snippets.toml in a tab, made with an explanation when there is none (a project may have its own in .aide/snippets.toml).";
    registry.add(ToolSpec::new("settings.edit_snippets", Level::Edit, snippets).command("Edit Snippets"), |ide: &mut Ide, _: NoArgs| {
        ide.edit_snippets().map_err(ToolError::failed)
    });
    let list = "Lists the commands with their shortcuts and whether the user changed them.";
    registry.add(ToolSpec::new("settings.shortcuts", Level::Read, list), |ide: &mut Ide, args: ShortcutsArgs| {
        Ok(ide.shortcut_rows(args.filter.as_deref().unwrap_or_default()))
    });
}
