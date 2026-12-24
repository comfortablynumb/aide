//! The Profile page over the editor area: the flame graph, in which each
//! function is as wide as the time it took, and the list of functions.

use crate::ide::{Focus, Ide};
use crate::run::Location;
use crate::tabs::DocId;
use crate::target::Target;
use crate::util::{reveal, rows_in};
use aide_profile::{Hot, Profile};
use aide_ui::{Key, KeyPress, Rect};

const PANEL: &str = "profile";
/// Height of a function in the flame graph.
pub(crate) const FRAME: f32 = 20.0;
/// Narrower functions are left out.
const NARROWEST: f32 = 1.5;
/// A function that has this share of the time is on the way to the rest.
const NEARLY_ALL: f64 = 0.98;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProfileView {
    #[default]
    Flame,
    Functions,
}

/// A profile being looked at.
pub struct Profiled {
    pub name: String,
    pub profile: Profile,
    /// The functions, the one that took longest itself first.
    pub hot: Vec<Hot>,
    /// Functions whose file is in the project.
    pub own: Vec<bool>,
    /// The node that is as wide as the page.
    pub zoom: usize,
    pub selected: usize,
    /// Levels, and rows of the list, above the part in view.
    pub level: usize,
    pub row: usize,
    pub scroll: usize,
}

impl Profiled {
    pub fn new(name: String, profile: Profile, root: Option<&str>) -> Self {
        let folder = root.map(|root| format!("{root}/"));
        let inside = |file: &Option<String>| file.as_deref().zip(folder.as_deref()).is_some_and(|(file, folder)| file.starts_with(folder));
        let own: Vec<bool> = profile.functions.iter().map(|function| inside(&function.file)).collect();
        let hot = profile.hot();
        let zoom = beginning(&profile, &own);
        Self { name, profile, hot, own, zoom, selected: zoom, level: 0, row: 0, scroll: 0 }
    }

    /// What part of the whole time a node or function took, of 100.
    pub fn percent(&self, time: u64) -> f64 {
        time as f64 * 100.0 / self.profile.total().max(1) as f64
    }

    /// The function the keys and buttons are about.
    pub fn chosen(&self, view: ProfileView) -> usize {
        match view {
            ProfileView::Flame => self.profile.nodes[self.selected].function,
            ProfileView::Functions => self.hot.get(self.row).map_or(0, |hot| hot.function),
        }
    }

    /// Makes a node as wide as the page.
    fn zoom_to(&mut self, node: usize) {
        (self.zoom, self.selected, self.level) = (node, node, 0);
    }

    /// The node beside the selected one, below the same caller.
    fn sibling(&self, forward: bool) -> Option<usize> {
        let siblings = &self.profile.nodes[self.profile.nodes[self.selected].parent?].children;
        let at = siblings.iter().position(|node| *node == self.selected)?;
        siblings.get(if forward { at + 1 } else { at.checked_sub(1)? }).copied()
    }
}

/// Where the interesting part begins: programs start with some functions
/// of their language, which call each other and nothing else.
fn beginning(profile: &Profile, own: &[bool]) -> usize {
    let mut node = 0;

    while !own[profile.nodes[node].function] {
        let most = profile.nodes[node].children.first().filter(|child| profile.nodes[**child].total as f64 >= profile.total() as f64 * NEARLY_ALL);
        let Some(next) = most else {
            break;
        };
        node = *next;
    }

    node
}

/// A function in the flame graph: `x` and `width` of a page that is as
/// wide as `width`, and how many functions are above it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placed {
    pub node: usize,
    pub level: usize,
    pub x: f32,
    pub width: f32,
}

/// Places the callers of the node zoomed to, that node, and all below it.
pub(crate) fn placed(profile: &Profile, zoom: usize, width: f32) -> Vec<Placed> {
    let mut found: Vec<Placed> = profile.path(zoom).into_iter().enumerate().map(|(level, node)| Placed { node, level, x: 0.0, width }).collect();
    let mut at = found.len() - 1;

    while let Some(above) = found.get(at).copied() {
        at += 1;
        let total = profile.nodes[above.node].total.max(1) as f32;
        let mut x = above.x;

        for child in &profile.nodes[above.node].children {
            let width = above.width * profile.nodes[*child].total as f32 / total;

            // The others are narrower still.
            if width < NARROWEST {
                break;
            }

            found.push(Placed { node: *child, level: above.level + 1, x, width });
            x += width;
        }
    }

    found
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ProfileRects {
    pub header: Rect,
    pub body: Rect,
}

#[derive(Default)]
pub struct ProfilePage {
    pub shown: bool,
    pub view: ProfileView,
    pub profiled: Option<Profiled>,
    pub(crate) rects: ProfileRects,
    /// The file that was active when the page was opened.
    tab: Option<DocId>,
}

impl Ide {
    pub(super) fn show_profile(&mut self, profiled: Profiled) {
        let seconds = profiled.profile.total() as f64 / 1_000_000.0;
        self.set_status(format!("{} used the processor for {seconds:.2} s", profiled.name));
        self.profile.page.profiled = Some(profiled);
        self.focus_profile();
    }

    /// Shows the page again.
    pub fn focus_profile(&mut self) {
        if self.profile.page.profiled.is_none() {
            return self.set_status("Nothing was profiled yet; use Profile");
        }

        self.agent.page.shown = false;
        self.editors.compare.shown = false;
        self.profile.page.shown = true;
        self.profile.page.tab = self.active_doc();
        self.dismiss_assist();
        self.focus = Focus::Panel(PANEL.into());
        self.request_redraw();
    }

    fn hide_profile(&mut self) {
        self.profile.page.shown = false;

        if self.focus == Focus::Panel(PANEL.into()) {
            self.focus = Focus::Editor;
        }

        self.request_redraw();
    }

    pub fn close_profile(&mut self) {
        self.hide_profile();
        self.profile.page.profiled = None;
    }

    /// The page gives way like the Compare page does.
    pub(crate) fn layout_profile(&mut self, mut area: Rect) {
        if !self.profile.page.shown {
            return;
        }

        let left = self.active_doc() != self.profile.page.tab && self.focus != Focus::Panel(PANEL.into());

        if self.focus == Focus::Editor || self.agent.page.shown || self.editors.compare.shown || left {
            self.profile.page.shown = false;
            return;
        }

        self.profile.page.rects = ProfileRects { header: area.take_top(self.metrics.row + 10.0), body: area };
        self.scroll_profile(0);
    }

    /// Changes what is looked at.
    fn with_profile(&mut self, change: impl FnOnce(&mut Profiled)) {
        if let Some(profiled) = &mut self.profile.page.profiled {
            change(profiled);
            self.request_redraw();
        }
    }

    pub fn set_profile_view(&mut self, view: ProfileView) {
        self.profile.page.view = view;
        self.request_redraw();
    }

    pub(crate) fn scroll_profile(&mut self, delta: isize) {
        let (page, row) = (&mut self.profile.page, self.metrics.row);
        let Some(profiled) = &mut page.profiled else {
            return;
        };

        match page.view {
            ProfileView::Flame => {
                let deepest = placed(&profiled.profile, profiled.zoom, page.rects.body.w).iter().map(|placed| placed.level + 1).max().unwrap_or(0);
                let most = deepest.saturating_sub(rows_in(page.rects.body, FRAME));
                profiled.level = profiled.level.saturating_add_signed(delta).min(most);
            }
            ProfileView::Functions => {
                let most = (profiled.hot.len() + 1).saturating_sub(rows_in(page.rects.body, row));
                profiled.scroll = profiled.scroll.saturating_add_signed(delta).min(most);
            }
        }

        self.request_redraw();
    }

    /// Makes the caller of the widest function the widest one.
    pub fn zoom_profile_out(&mut self) {
        self.with_profile(|profiled| {
            let node = profiled.zoom;
            profiled.zoom_to(profiled.profile.nodes[node].parent.unwrap_or(0));
            profiled.selected = node;
        });
    }

    /// Zooms to the call of the function `name` that took longest.
    pub fn zoom_profile_to(&mut self, name: &str) -> Result<(), String> {
        let profiled = self.profile.page.profiled.as_mut().ok_or("nothing was profiled yet")?;
        let nodes = (0..profiled.profile.nodes.len()).filter(|node| profiled.profile.function(*node).name == name);
        let node = nodes.max_by_key(|node| (profiled.profile.nodes[*node].total, std::cmp::Reverse(*node))).ok_or_else(|| format!("`{name}` was not seen"))?;
        profiled.zoom_to(node);
        self.profile.page.view = ProfileView::Flame;
        self.request_redraw();
        Ok(())
    }

    /// A click makes a function as wide as the page; the second one of a
    /// double click opens its code.
    pub(crate) fn click_profile(&mut self, target: Option<Target>, clicks: u8) {
        self.focus = Focus::Panel(PANEL.into());

        match target {
            Some(Target::ProfileFrame(node)) => self.click_frame(node, clicks),
            Some(Target::ProfileRow(row)) => self.click_function(row, clicks),
            _ => {}
        }
    }

    fn click_frame(&mut self, node: usize, clicks: u8) {
        if clicks >= 2 {
            return self.open_profile_source();
        }

        self.with_profile(|profiled| profiled.zoom_to(node));
    }

    fn click_function(&mut self, row: usize, clicks: u8) {
        self.with_profile(|profiled| profiled.row = row);

        if clicks >= 2 {
            self.open_profile_source();
        }
    }

    /// Opens the code of the selected function.
    pub fn open_profile_source(&mut self) {
        let page = &self.profile.page;
        let Some(function) = page.profiled.as_ref().map(|profiled| profiled.profile.functions[profiled.chosen(page.view)].clone()) else {
            return;
        };
        let Some(path) = function.file.filter(|path| self.services.fs.is_file(path)) else {
            return self.set_status(format!("The code of {} is not on this computer, or the profiler does not say where it is", function.name));
        };

        if let Err(error) = self.open_location(&Location { path, line: function.line.unwrap_or(1), column: 1 }) {
            self.set_status(error.to_string());
        }
    }

    /// Keys of the page.
    pub(crate) fn profile_key(&mut self, press: &KeyPress) -> bool {
        if !self.profile.page.shown || self.focus != Focus::Panel(PANEL.into()) || press.modifiers.is_command() {
            return false;
        }

        match (press.key, self.profile.page.view) {
            (Key::Escape, _) => self.hide_profile(),
            (Key::F(4), _) => self.open_profile_source(),
            (Key::Tab, view) => self.set_profile_view(if view == ProfileView::Flame { ProfileView::Functions } else { ProfileView::Flame }),
            (Key::Backspace, ProfileView::Flame) => self.zoom_profile_out(),
            (Key::Enter, ProfileView::Flame) => self.with_profile(|profiled| profiled.zoom_to(profiled.selected)),
            (Key::Enter, ProfileView::Functions) => self.open_profile_source(),
            (key, ProfileView::Flame) => return self.move_in_flame(key),
            (key, ProfileView::Functions) => return self.move_in_functions(key),
        }

        true
    }

    /// Up goes to the caller, Down to the call that took longest.
    fn move_in_flame(&mut self, key: Key) -> bool {
        let Some(profiled) = &mut self.profile.page.profiled else {
            return false;
        };
        let node = &profiled.profile.nodes[profiled.selected];
        let next = match key {
            Key::Up => node.parent,
            Key::Down => node.children.first().copied(),
            Key::Left => profiled.sibling(false),
            Key::Right => profiled.sibling(true),
            Key::Home => Some(0),
            _ => return false,
        };

        if let Some(next) = next {
            profiled.selected = next;
            let path = profiled.profile.path(next);

            // What is outside the widest function is not in view.
            if !path.contains(&profiled.zoom) {
                profiled.zoom_to(next);
            }

            let rows = rows_in(self.profile.page.rects.body, FRAME).max(1);
            profiled.level = reveal(profiled.level, path.len() - 1, rows);
        }

        self.request_redraw();
        true
    }

    fn move_in_functions(&mut self, key: Key) -> bool {
        let rows = rows_in(self.profile.page.rects.body, self.metrics.row).saturating_sub(1).max(1);
        let Some(profiled) = &mut self.profile.page.profiled else {
            return false;
        };
        let delta = match key {
            Key::Up => -1,
            Key::Down => 1,
            Key::PageUp => -(rows as isize),
            Key::PageDown => rows as isize,
            Key::Home => isize::MIN,
            Key::End => isize::MAX,
            _ => return false,
        };
        profiled.row = profiled.row.saturating_add_signed(delta).min(profiled.hot.len().saturating_sub(1));
        profiled.scroll = reveal(profiled.scroll, profiled.row, rows);
        self.request_redraw();
        true
    }

    /// What the tooltip says about a function in the flame graph.
    pub(crate) fn profile_tip(&self, node: usize) -> Option<String> {
        let profiled = self.profile.page.profiled.as_ref()?;
        let (function, node) = (profiled.profile.functions.get(profiled.profile.nodes.get(node)?.function)?, &profiled.profile.nodes[node]);
        let place = function.file.as_deref().map(|file| format!("\n{file}{}", function.line.map(|line| format!(":{line}")).unwrap_or_default()));
        let share = profiled.percent(node.total);
        Some(format!("{}\n{} with what it calls ({share:.1}%), {} itself{}", function.name, millis(node.total), millis(node.own), place.unwrap_or_default()))
    }
}

/// A time as it is shown: `12.3 ms`, `1.20 s`.
pub(crate) fn millis(micros: u64) -> String {
    match micros {
        0 => "0 ms".to_string(),
        _ if micros < 1_000_000 => format!("{:.1} ms", micros as f64 / 1000.0),
        _ => format!("{:.2} s", micros as f64 / 1_000_000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{config, ide, profile, settle};
    use super::*;
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::Modifiers;

    #[test]
    fn functions_are_as_wide_as_their_time() {
        let profile = profile();
        let all = placed(&profile, 0, 1000.0);
        let place = |name: &str| all.iter().find(|placed| profile.function(placed.node).name == name).map(|placed| (placed.level, placed.x, placed.width));
        assert_eq!((place("main"), place("work"), place("lib::step")), (Some((2, 0.0, 1000.0)), Some((3, 0.0, 900.0)), Some((3, 900.0, 100.0))));
        let work = all.iter().find(|placed| placed.width == 900.0).unwrap().node;
        let zoomed = placed(&profile, work, 1000.0);
        assert_eq!(zoomed.iter().map(|placed| placed.width.round()).collect::<Vec<_>>(), [1000.0, 1000.0, 1000.0, 1000.0, 667.0]);
        assert_eq!((millis(1500), millis(2_345_000)), ("1.5 ms".to_string(), "2.35 s".to_string()));
    }

    fn key(ide: &mut Ide, key: Key) {
        assert!(ide.profile_key(&KeyPress { key, modifiers: Modifiers::NONE, text: None }), "{key:?}");
        ide.paint();
    }

    #[test]
    fn the_page_is_walked_with_keys_and_clicks() {
        let mut ide = ide(config(&[&["/w/app"]]), MockProcessHost::new().on("/w/app", MockRun::ok("")));
        ide.start_profile(None).unwrap();
        settle(&mut ide);
        ide.paint();
        let selected = |ide: &Ide| {
            let profiled = ide.profile.page.profiled.as_ref().unwrap();
            (profiled.profile.function(profiled.selected).name.clone(), profiled.profile.function(profiled.zoom).name.clone())
        };
        assert_eq!(selected(&ide), ("main".into(), "main".into()), "the start of the language is skipped");
        key(&mut ide, Key::Down);
        assert_eq!(selected(&ide), ("work".into(), "main".into()));
        key(&mut ide, Key::Right);
        assert_eq!(selected(&ide).0, "lib::step");
        key(&mut ide, Key::Left);
        key(&mut ide, Key::Enter);
        assert_eq!(selected(&ide), ("work".into(), "work".into()));
        key(&mut ide, Key::Backspace);
        assert_eq!(selected(&ide), ("work".into(), "main".into()));
        assert!(ide.scene.nodes.iter().any(|node| node.role == "frame" && node.label == "work"));
        key(&mut ide, Key::Tab);
        let rows: Vec<&str> = ide.scene.nodes.iter().filter(|node| node.role == "function").map(|node| node.label.as_str()).collect();
        assert_eq!(rows, ["lib::step", "work", "rt::start", "main"]);
        key(&mut ide, Key::Enter);
        assert!(ide.profile.page.shown && ide.status.contains("not on this computer"));
        key(&mut ide, Key::Down);
        key(&mut ide, Key::F(4));
        assert_eq!(ide.editors.active_document().and_then(|document| document.path.as_deref()), Some("/w/src/main.rs"));
        assert!(!ide.profile.page.shown, "the page makes room for the code");
        ide.focus_profile();
        ide.zoom_profile_to("lib::step").unwrap();
        ide.paint();
        assert!(ide.zoom_profile_to("nothing").is_err());
        assert!(ide.tooltip_text(&Target::ProfileFrame(3)).unwrap().contains("90.0 ms with what it calls (90.0%), 30.0 ms itself\n/w/src/main.rs:1"));
        ide.run_command("window.toggle_bottom", serde_json::json!({})).unwrap();
        ide.run_command("window.toggle_bottom", serde_json::json!({})).unwrap();
        ide.paint();
        assert!(ide.profile.page.shown, "a tool window that closes leaves the page where it was");
        ide.close_profile();
        ide.paint();
        assert!(!ide.editors_covered() && ide.profile.page.profiled.is_none());
    }
}
