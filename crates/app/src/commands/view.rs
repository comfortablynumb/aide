//! How a file is shown: the dialect SQL is coloured as, and the
//! rendered view of Markdown.

use crate::ide::Ide;
use crate::prefs::Pref;
use aide_syntax::SqlDialect;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_workspace::Encoding;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize, JsonSchema)]
struct DialectArgs {
    /// `standard`, `postgresql`, `mysql`, `sqlite` or `sqlserver`.
    dialect: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct EncodingArgs {
    /// `UTF-8`, `UTF-8 BOM`, `UTF-16 LE`, `UTF-16 BE` or `Windows-1252`.
    encoding: String,
}

fn register_encoding(registry: &mut Registry<Ide>) {
    let menu = "Opens the list of ways to store the active file (UTF-8, UTF-16, Windows-1252).";
    registry.add(ToolSpec::new("file.select_encoding", Level::Edit, menu).command("Select File Encoding..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_encoding_menu();
        Ok(())
    });
    let set = "Stores the active file as `encoding` from the next saving on. Files keep the encoding they were read in otherwise.";
    registry.add(ToolSpec::new("file.set_encoding", Level::Edit, set), |ide: &mut Ide, args: EncodingArgs| {
        let encoding = Encoding::ALL.into_iter().find(|encoding| encoding.name().eq_ignore_ascii_case(args.encoding.trim()));
        ide.set_encoding(encoding.ok_or_else(|| ToolError::failed(format!("unknown encoding `{}`", args.encoding)))?).map_err(ToolError::failed)
    });
}

fn register_wrap(registry: &mut Registry<Ide>) {
    let wrap = "Shows lines wider than the window on several rows, or on one again, in the active tab. Returns whether it wraps now. \
                The setting `word_wrap` decides for the other tabs.";
    registry.add(ToolSpec::new("view.toggle_word_wrap", Level::Edit, wrap).command("Toggle Word Wrap"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_word_wrap().map(|wraps| json!({ "wraps": wraps })).ok_or_else(|| ToolError::failed("no file is open"))
    });
}

fn register_outline(registry: &mut Registry<Ide>) {
    let toggles = [
        (
            "view.toggle_sticky_scroll",
            "Toggle Sticky Scroll",
            "Keeps the first lines of the blocks in view at the top of the editor, or no longer.",
            Pref::StickyScroll,
        ),
        (
            "view.toggle_breadcrumbs",
            "Toggle Breadcrumbs",
            "Shows the path of the file and the blocks around the caret over the text, or hides them.",
            Pref::Breadcrumbs,
        ),
    ];

    for (name, title, what, pref) in toggles {
        let spec = ToolSpec::new(name, Level::Edit, format!("{what} The choice is saved in the user settings.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| ide.change_pref(pref, true).map_err(ToolError::failed));
    }

    let list = "Lists the functions and types beside the one around the caret, to go to one of them (interactive).";
    registry.add(ToolSpec::new("nav.show_breadcrumbs", Level::Read, list).command("Show Breadcrumbs"), |ide: &mut Ide, _: NoArgs| {
        ide.show_breadcrumbs().map_err(ToolError::failed)
    });
    let around = "The blocks around the caret of the active file, the outermost first: name, kind and line (from 1). Needs no language server.";
    registry.add(ToolSpec::new("nav.breadcrumbs", Level::Read, around), |ide: &mut Ide, _: NoArgs| {
        ide.sync_outlines();
        let path = ide.editors.active_document().ok_or_else(|| ToolError::failed("no file is open"))?.path.clone();
        let scope = |scope: &aide_editor::Scope| json!({ "name": scope.label, "kind": scope.kind, "line": scope.line + 1 });
        Ok(json!({ "path": path, "scopes": ide.editors.outlines.active.around.iter().map(scope).collect::<Vec<_>>() }))
    });
}

fn register_pictures(registry: &mut Registry<Ide>) {
    let minimap = "Shows the file in small beside the scroll bar, or hides it, and saves the choice in the user settings.";
    registry.add(ToolSpec::new("view.toggle_minimap", Level::Edit, minimap).command("Toggle Minimap"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_minimap().map_err(ToolError::failed)
    });
    let actual = "Shows the image of the active tab with one pixel of the screen for each of its own; view.zoom_reset fits it into the tab.";
    registry.add(ToolSpec::new("view.picture_actual_size", Level::Read, actual).command("Image: Actual Size"), |ide: &mut Ide, _: NoArgs| {
        ide.picture_actual_size().map_err(ToolError::failed)
    });
}

#[derive(Deserialize, JsonSchema)]
struct LinkArgs {
    /// What stands between the round brackets of the link.
    target: String,
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("view", "How the active tab shows its file.");
    register_encoding(registry);
    register_wrap(registry);
    register_pictures(registry);
    register_outline(registry);
    registry.toolset("sql", "SQL files: the dialect they are coloured as.");
    registry.toolset("markdown", "Markdown files: their rendered view.");
    let menu = "Opens the list of SQL dialects (Standard SQL, PostgreSQL, MySQL / MariaDB, SQLite, SQL Server); choosing one colours SQL files as it.";
    registry.add(ToolSpec::new("sql.select_dialect", Level::Edit, menu).command("SQL: Select Dialect..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_sql_dialect_menu();
        Ok(())
    });
    let set = "Colours SQL files as `dialect` (standard, postgresql, mysql, sqlite, sqlserver) and keeps it in the user settings ([sql] dialect). \
               Files whose extension names a dialect (.pgsql, .mysql) keep theirs. Returns the dialect in use, which a project setting can override.";
    registry.add(ToolSpec::new("sql.set_dialect", Level::Edit, set), |ide: &mut Ide, args: DialectArgs| {
        let dialect = SqlDialect::from_id(&args.dialect).ok_or_else(|| ToolError::failed(format!("unknown SQL dialect `{}`", args.dialect)))?;
        ide.set_sql_dialect(dialect).map_err(ToolError::failed)?;
        Ok(json!({ "dialect": ide.sql_dialect().id() }))
    });
    let preview =
        "Switches the active Markdown file between its text and its rendered view (headings, lists, code, tables). Returns whether the rendered view is shown.";
    registry.add(ToolSpec::new("markdown.toggle_preview", Level::Edit, preview).command("Markdown: Toggle Rendered View"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_markdown_preview().map(|shown| json!({ "rendered": shown })).map_err(ToolError::failed)
    });
    let beside =
        "Shows the rendered view of the active Markdown file beside its text, which it follows, or only the text again. Returns whether both are shown.";
    registry.add(ToolSpec::new("markdown.toggle_side_by_side", Level::Edit, beside).command("Markdown: Toggle Side by Side"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_markdown_beside().map(|shown| json!({ "side_by_side": shown })).map_err(ToolError::failed)
    });
    let copy = "Copies the text selected in the rendered view of a Markdown file, as it reads.";
    registry.add(ToolSpec::new("markdown.copy", Level::Edit, copy).command("Markdown: Copy from Rendered View"), |ide: &mut Ide, _: NoArgs| {
        ide.copy_markdown().map_err(ToolError::failed)
    });
    let all = "Selects all of the rendered view of the active Markdown file; markdown.copy copies it.";
    registry.add(ToolSpec::new("markdown.select_all", Level::Edit, all).command("Markdown: Select All of Rendered View"), |ide: &mut Ide, _: NoArgs| {
        ide.select_all_markdown().map_err(ToolError::failed)
    });
    let open = "Follows a link of the active Markdown file: a web address (opened in the user's browser), `#heading`, or the path of a file relative to it.";
    registry.add(ToolSpec::new("markdown.open_link", Level::Execute, open), |ide: &mut Ide, args: LinkArgs| {
        ide.open_markdown_link(&args.target).map_err(ToolError::failed)
    });
}
