//! The list under the run configuration selector of the toolbar: the
//! saved configurations, then a few of the detected ones per language
//! under the language's name, and the way to the dialog that changes
//! them. A language with more than a few has a row that lists them all.

use crate::ide::Ide;
use crate::menu::{ContextMenu, MenuAction, MenuItem};
use crate::target::Target;
use aide_runner::{Action, RunConfig, Toolchain};
use aide_ui::Point;

/// How many detected configurations a language shows before "more".
const SHOWN: usize = 4;
const SAVED: &str = "Saved";
/// The groups that come first, in order; those of other languages
/// follow as their configurations were found.
const GROUPS: [&str; 4] = [SAVED, "Rust", "Go", C_GROUP];
const C_GROUP: &str = "C / C++";

fn group_of(config: &RunConfig) -> &'static str {
    match config.toolchain {
        Toolchain::Custom => SAVED,
        Toolchain::Cargo => "Rust",
        Toolchain::Go => "Go",
        Toolchain::CMake | Toolchain::Make | Toolchain::File => C_GROUP,
        Toolchain::Script => config.language.unwrap_or("Other"),
    }
}

fn groups_of(configs: &[RunConfig]) -> Vec<&'static str> {
    let mut groups = GROUPS.to_vec();

    for group in configs.iter().map(group_of) {
        if !groups.contains(&group) {
            groups.push(group);
        }
    }

    groups
}

/// The few configurations of a language worth showing first: two that
/// run a program, one that tests, one that builds, filled up in order
/// when there are fewer of a kind; and the one in use.
fn suggested<'a>(configs: &[&'a RunConfig], current: Option<&str>) -> Vec<&'a RunConfig> {
    let of = |action: Action, count: usize| configs.iter().filter(move |config| config.action == action).take(count);
    let mut picked: Vec<&str> = of(Action::Run, 2).chain(of(Action::Test, 1)).chain(of(Action::Build, 1)).map(|config| config.name.as_str()).collect();

    for config in configs {
        if picked.len() < SHOWN && !picked.contains(&config.name.as_str()) {
            picked.push(&config.name);
        }
    }

    picked.extend(current);
    configs.iter().filter(|config| picked.contains(&config.name.as_str())).copied().collect()
}

/// The rows of one group: its title, its configurations (all of them
/// when `whole`), and the row that lists the rest.
fn group_rows(group: &'static str, configs: &[&RunConfig], (current, whole): (Option<&str>, bool)) -> Vec<MenuItem> {
    let row = |label: String, action: MenuAction| MenuItem { label, action, separated: false, checked: false };
    let shown = if whole || group == SAVED { configs.to_vec() } else { suggested(configs, current) };
    let mut rows = vec![row(group.to_string(), MenuAction::Heading)];

    for config in &shown {
        let checked = Some(config.name.as_str()) == current;
        rows.push(MenuItem { checked, ..row(config.name.clone(), MenuAction::SelectConfig(config.name.clone())) });
    }

    if shown.len() < configs.len() {
        rows.push(row(format!("{} more {group} configurations...", configs.len() - shown.len()), MenuAction::MoreConfigs(group)));
    }

    rows
}

impl Ide {
    /// The rows of the list; `whole` names the language shown in full.
    fn config_menu_rows(&self, whole: Option<&str>) -> Vec<MenuItem> {
        let current = self.run.current().map(|config| config.name.clone());
        let mut items: Vec<MenuItem> = Vec::new();

        for group in groups_of(&self.run.configs) {
            // A name is listed once: choosing is by name.
            let mut seen = std::collections::BTreeSet::new();
            let of_group = self.run.configs.iter().filter(|config| group_of(config) == group);
            let configs: Vec<&RunConfig> = of_group.filter(|config| seen.insert(config.name.as_str())).collect();

            if configs.is_empty() {
                continue;
            }

            let mut rows = group_rows(group, &configs, (current.as_deref(), whole == Some(group)));
            rows[0].separated = !items.is_empty();

            if group == C_GROUP {
                rows.extend(self.build_type_row());
            }

            items.extend(rows);
        }

        let edit = MenuAction::Command("run.edit_configurations");
        items.push(MenuItem { label: "Edit Configurations...".to_string(), action: edit, separated: !items.is_empty(), checked: false });
        items
    }

    /// Opens the list under the run configuration selector.
    pub(crate) fn open_config_menu(&mut self) {
        self.open_config_menu_showing(None);
    }

    /// Opens the list with every configuration of the language `whole`.
    pub(crate) fn open_config_menu_showing(&mut self, whole: Option<&str>) {
        let selector = Target::Command("run.configuration_menu".into());
        let under = self.scene.hits.iter().find(|hit| hit.target == selector).map(|hit| Point::new(hit.rect.x, hit.rect.bottom() + 2.0));
        let items = self.config_menu_rows(whole);
        self.menu = Some(ContextMenu { origin: under.unwrap_or(Point::new((self.size.x - 420.0).max(0.0), 40.0)), items, selected: None });
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/Cargo.toml", "[package]\nname = \"w\"\n")));
        ide.open_folder("/w").unwrap();
        let cargo = |name: &str, action: Action| RunConfig::new(name, action, Toolchain::Cargo);
        let runs = (1..=5).map(|index| cargo(&format!("run bin{index}"), Action::Run));
        let tests = (1..=3).map(|index| cargo(&format!("test t{index}"), Action::Test));
        ide.run.configs = runs.chain(tests).chain([cargo("cargo build", Action::Build)]).collect();
        ide.run.configs.push(RunConfig::new("go run .", Action::Run, Toolchain::Go));
        ide.run.configs.push(RunConfig::new("Serve", Action::Run, Toolchain::Custom));
        ide.run.configs.push(RunConfig::new("cargo build", Action::Build, Toolchain::Cargo));
        ide
    }

    fn labels(ide: &Ide) -> Vec<&str> {
        ide.menu.as_ref().unwrap().items.iter().map(|item| item.label.as_str()).collect()
    }

    #[test]
    fn a_few_configurations_are_listed_per_language_under_its_name() {
        let mut ide = ide();
        ide.open_config_menu();
        let expected = [
            "Saved",
            "Serve",
            "Rust",
            "run bin1",
            "run bin2",
            "test t1",
            "cargo build",
            "5 more Rust configurations...",
            "Go",
            "go run .",
            "Edit Configurations...",
        ];
        assert_eq!(labels(&ide), expected);
        let items = &ide.menu.as_ref().unwrap().items;
        assert!(items[2].separated && items[8].separated && items[10].separated && !items[0].separated && !items[3].separated);
        assert!(items[3].checked, "the first one that runs is the one in use");
    }

    #[test]
    fn other_languages_follow_as_they_were_found() {
        let mut ide = ide();
        let script = |name: &str, language| RunConfig { language, ..RunConfig::new(name, Action::Run, Toolchain::Script) };
        let (npm, python) = (Some("JavaScript"), Some("Python"));
        let found = [script("npm run dev", npm), script("app.py", python), script("npm start", npm), script("odd", None)];
        ide.run.configs = found.into_iter().chain([RunConfig::new("go run .", Action::Run, Toolchain::Go)]).collect();
        ide.open_config_menu();
        let expected = ["Go", "go run .", "JavaScript", "npm run dev", "npm start", "Python", "app.py", "Other", "odd", "Edit Configurations..."];
        assert_eq!(labels(&ide), expected);
    }

    #[test]
    fn the_one_in_use_is_always_listed_and_more_lists_the_whole_language() {
        let mut ide = ide();
        ide.select_run_config("test t3").unwrap();
        ide.open_config_menu();
        assert_eq!(labels(&ide)[3..9], ["run bin1", "run bin2", "test t1", "test t3", "cargo build", "4 more Rust configurations..."]);
        let more = labels(&ide).iter().position(|label| label.ends_with("more Rust configurations...")).unwrap();
        ide.click_menu(Some(Target::MenuRow(more)));
        let whole = labels(&ide);
        assert_eq!((whole.len(), whole[2], whole[7], whole[12]), (15, "Rust", "run bin5", "Go"), "{whole:?}");
        let pick = whole.iter().position(|label| *label == "run bin5").unwrap();
        ide.click_menu(Some(Target::MenuRow(pick)));
        assert!(ide.menu.is_none());
        assert_eq!(ide.run.current().map(|config| config.name.as_str()), Some("run bin5"));
    }

    #[test]
    fn the_keyboard_passes_over_the_titles() {
        let mut ide = ide();
        ide.open_config_menu();
        let down = KeyPress { key: Key::Down, modifiers: Modifiers::NONE, text: None };
        ide.menu_key(&down);
        assert_eq!(ide.menu.as_ref().unwrap().selected, Some(1), "Saved is a title");
        ide.menu_key(&down);
        assert_eq!(ide.menu.as_ref().unwrap().selected, Some(3), "so is Rust");
        ide.menu_key(&KeyPress { key: Key::Up, ..down.clone() });
        assert_eq!(ide.menu.as_ref().unwrap().selected, Some(1));
    }
}
