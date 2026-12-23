//! How a file is shown: the dialect SQL is coloured as, and the
//! rendered view of Markdown.

use crate::ide::Ide;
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

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("view", "How the active tab shows its file.");
    register_encoding(registry);
    register_wrap(registry);
    register_pictures(registry);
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
}
