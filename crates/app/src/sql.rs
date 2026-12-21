//! The dialect SQL files are coloured as: chosen from a menu, kept in
//! the user settings (`[sql] dialect`), overridden by a project's.

use crate::ide::Ide;
use crate::menu::{ContextMenu, MenuAction, MenuItem};
use aide_syntax::SqlDialect;
use aide_ui::Point;
use aide_workspace::extension_of;

impl Ide {
    /// The dialect of the settings: the project's before the user's.
    pub fn sql_dialect(&self) -> SqlDialect {
        let chosen = self.settings.project.sql.dialect.as_deref().or(self.settings.user.sql.dialect.as_deref());
        chosen.and_then(SqlDialect::from_id).unwrap_or_default()
    }

    /// The dialect of the file at `path`: the one its extension names
    /// (`.pgsql`, `.mysql`), else the one of the settings.
    pub(crate) fn sql_dialect_of(&self, path: &str) -> SqlDialect {
        SqlDialect::for_extension(&extension_of(path)).unwrap_or_else(|| self.sql_dialect())
    }

    /// Colours every open SQL file as its dialect is now.
    pub(crate) fn apply_sql_dialect(&mut self) {
        let paths: Vec<String> = self.editors.documents().filter_map(|document| document.path.clone()).collect();
        let dialects: Vec<(String, SqlDialect)> =
            paths.into_iter().map(|path| (self.sql_dialect_of(&path), path)).map(|(dialect, path)| (path, dialect)).collect();

        for document in self.editors.documents_mut() {
            let dialect = dialects.iter().find(|(path, _)| Some(path) == document.path.as_ref()).map(|(_, dialect)| *dialect);

            if let Some(dialect) = dialect {
                document.set_sql_dialect(dialect);
            }
        }

        self.request_redraw();
    }

    /// Makes `dialect` the one of the user settings and of the open files.
    pub fn set_sql_dialect(&mut self, dialect: SqlDialect) -> Result<(), String> {
        self.settings.user.sql.dialect = Some(dialect.id().to_string());
        self.save_user_settings()?;
        self.apply_sql_dialect();
        let overridden = self.settings.project.sql.dialect.is_some();
        let note = if overridden { " (this project's settings choose another)" } else { "" };
        self.set_status(format!("SQL dialect: {}{note}", dialect.label()));
        Ok(())
    }

    /// Opens the list of dialects, the one in use ticked, above the
    /// status bar where the language of the file is shown.
    pub(crate) fn open_sql_dialect_menu(&mut self) {
        let current = self.sql_dialect();
        let item = |dialect: SqlDialect| MenuItem {
            label: dialect.label().to_string(),
            action: MenuAction::SqlDialect(dialect),
            separated: false,
            checked: dialect == current,
        };
        let items: Vec<MenuItem> = SqlDialect::ALL.into_iter().map(item).collect();
        let origin = Point::new((self.size.x - 290.0).max(0.0), (self.size.y - 30.0 - items.len() as f32 * 26.0).max(0.0));
        self.menu = Some(ContextMenu { origin, items, selected: None });
        self.request_redraw();
    }

    /// The language of the active file for the status bar; an SQL file
    /// also names its dialect.
    pub(crate) fn language_label(&self) -> String {
        let Some(document) = self.editors.active_document() else {
            return String::new();
        };
        let language = document.language.clone().unwrap_or_else(|| "plain text".to_string());

        match document.lexical().and_then(|lexical| lexical.sql_dialect()) {
            Some(dialect) => format!("{language} ({})", dialect.label()),
            None => language,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use crate::target::Target;
    use aide_workspace::MemoryFs;

    fn scopes(ide: &Ide, line: usize) -> Vec<String> {
        let document = ide.editors.active_document().unwrap();
        aide_editor::display_line(document, line)
            .runs
            .into_iter()
            .filter(|run| !run.scope.is_empty())
            .map(|run| format!("{}:{}", run.text, run.scope))
            .collect()
    }

    #[test]
    fn sql_files_are_coloured_as_the_chosen_dialect() {
        let fs = MemoryFs::new().with_file("/w/a.sql", "select 1 returning x\n/* open\nstill */ select 2\n").with_file("/w/b.pgsql", "returning\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.sql").unwrap();
        assert_eq!(ide.language_label(), "sql (Standard SQL)");
        assert_eq!(scopes(&ide, 0), ["select:keyword", "1:number"]);
        assert_eq!(scopes(&ide, 2), ["still */:comment", "select:keyword", "2:number"], "a comment opened on an earlier line");

        ide.open_sql_dialect_menu();
        let menu = ide.menu.as_ref().unwrap();
        assert_eq!(menu.items.iter().map(|item| (item.label.as_str(), item.checked)).collect::<Vec<_>>()[..2], [("Standard SQL", true), ("PostgreSQL", false)]);
        ide.click_menu(Some(Target::MenuRow(1)));
        assert_eq!((ide.language_label().as_str(), ide.status.as_str()), ("sql (PostgreSQL)", "SQL dialect: PostgreSQL"));
        assert_eq!(scopes(&ide, 0), ["select:keyword", "1:number", "returning:keyword"]);
        assert!(ide.services.fs.read_to_string("/user/settings.toml").unwrap().contains("dialect = \"postgresql\""));

        ide.set_sql_dialect(SqlDialect::MySql).unwrap();
        ide.open_file("/w/b.pgsql").unwrap();
        assert_eq!(ide.language_label(), "sql (PostgreSQL)", "the extension names the dialect");
    }

    #[test]
    fn a_project_setting_wins_over_the_users() {
        let fs = MemoryFs::new()
            .with_file("/w/a.sql", "x")
            .with_file("/w/.aide/settings.toml", "[sql]\ndialect = \"sqlite\"\n")
            .with_file("/user/settings.toml", "[sql]\ndialect = \"mysql\"\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.sql").unwrap();
        assert_eq!(ide.language_label(), "sql (SQLite)");
        ide.set_sql_dialect(SqlDialect::SqlServer).unwrap();
        assert!(ide.status.ends_with("(this project's settings choose another)") && ide.language_label() == "sql (SQLite)");
    }
}
