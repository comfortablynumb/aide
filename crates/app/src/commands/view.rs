//! How a file is shown: the dialect SQL is coloured as, and the
//! rendered view of Markdown.

use crate::ide::Ide;
use aide_syntax::SqlDialect;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize, JsonSchema)]
struct DialectArgs {
    /// `standard`, `postgresql`, `mysql`, `sqlite` or `sqlserver`.
    dialect: String,
}

pub fn register(registry: &mut Registry<Ide>) {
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
