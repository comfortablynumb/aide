//! The order of the editor tabs: moving them with the mouse or with
//! commands, and pinning them. Pinned tabs come first and stay open when
//! several tabs are closed at once.

use crate::ide::Ide;
use crate::tabs::Editors;
use crate::target::Target;
use aide_ui::Point;

/// Where tab `index` is after the one at `from` went to `to`.
fn index_after_move(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

impl Editors {
    fn pinned_count(&self) -> usize {
        self.tabs.iter().filter(|tab| tab.pinned).count()
    }

    /// Moves a tab to place `to`, or as near as the pinned tabs allow.
    /// Returns where it is then.
    pub fn move_tab(&mut self, from: usize, to: usize) -> usize {
        let Some(tab) = self.tabs.get(from) else {
            return from;
        };
        let pinned = self.pinned_count();
        let to = if tab.pinned { to.min(pinned - 1) } else { to.clamp(pinned, self.tabs.len() - 1) };
        self.place_tab(from, to);
        to
    }

    fn place_tab(&mut self, from: usize, to: usize) {
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.active.map(|active| index_after_move(active, from, to));

        if let Some(split) = &mut self.split {
            split.other = index_after_move(split.other, from, to);
        }
    }

    /// Pins a tab after the other pinned ones, or puts it back among the
    /// rest. Returns where it is then.
    pub fn set_pinned(&mut self, index: usize, pinned: bool) -> usize {
        if self.tabs.get(index).is_none_or(|tab| tab.pinned == pinned) {
            return index;
        }

        let to = if pinned { self.pinned_count() } else { self.pinned_count() - 1 };
        self.tabs[index].pinned = pinned;
        self.tabs[index].preview = false;
        self.place_tab(index, to);
        to
    }
}

impl Ide {
    /// Pins the tab, or lets go of it. Returns whether it is pinned now.
    pub fn toggle_pin(&mut self, index: usize) -> Option<bool> {
        let pinned = !self.editors.tabs.get(index)?.pinned;
        self.editors.set_pinned(index, pinned);
        self.request_redraw();
        Some(pinned)
    }

    /// Moves the active tab one place to the left or to the right.
    pub fn shift_tab(&mut self, delta: isize) {
        if let Some(active) = self.editors.active {
            self.editors.move_tab(active, active.saturating_add_signed(delta));
            self.request_redraw();
        }
    }

    /// A tab is dragged along the row: it changes places with the one
    /// under the mouse once that is more than half passed.
    pub(crate) fn drag_tab(&mut self, index: usize, position: Point) {
        let over = |target: &Target| match target {
            Target::Tab(over) | Target::TabClose(over) | Target::TabPin(over) => Some(*over),
            _ => None,
        };
        let Some(other) = self.target_at(position).as_ref().and_then(over).filter(|other| *other != index) else {
            return;
        };
        let Some(rect) = self.scene.hits.iter().find(|hit| hit.target == Target::Tab(other)).map(|hit| hit.rect) else {
            return;
        };
        let middle = rect.x + rect.w / 2.0;
        let passed = if other > index { position.x > middle } else { position.x < middle };

        if passed {
            let at = self.editors.move_tab(index, other);
            self.input.dragging = Some(Target::Tab(at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::close::CloseTabs;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Modifiers, MouseButton, Rect};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = ["a", "b", "c", "d"].iter().fold(MemoryFs::new(), |fs, name| fs.with_file(&format!("/w/{name}.rs"), "x"));
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();

        for name in ["a", "b", "c", "d"] {
            ide.open_file(&format!("/w/{name}.rs")).unwrap();
        }

        ide.paint();
        ide
    }

    fn titles(ide: &Ide) -> String {
        (0..ide.editors.tabs.len()).map(|index| ide.editors.title(index).replace(".rs", "")).collect()
    }

    fn rect_of(ide: &Ide, target: &Target) -> Rect {
        ide.scene.hits.iter().find(|hit| hit.target == *target).map(|hit| hit.rect).unwrap()
    }

    #[test]
    fn moving_a_tab_keeps_the_active_one_and_the_split() {
        let mut ide = ide();
        ide.editors.activate(1);
        ide.editors.split = Some(crate::tabs::Split { other: 3, active_on_right: false });
        assert_eq!(ide.editors.move_tab(3, 0), 0);
        assert_eq!((titles(&ide).as_str(), ide.editors.active, ide.editors.split.unwrap().other), ("dabc", Some(2), 0));
        ide.shift_tab(1);
        assert_eq!((titles(&ide).as_str(), ide.editors.active), ("dacb", Some(3)));
        ide.shift_tab(1);
        assert_eq!(titles(&ide), "dacb", "it is the last one");
    }

    #[test]
    fn pinned_tabs_come_first_and_stay_open() {
        let mut ide = ide();
        assert_eq!((ide.toggle_pin(2), titles(&ide).as_str()), (Some(true), "cabd"));
        ide.toggle_pin(3);
        assert_eq!((titles(&ide).as_str(), ide.editors.active), ("cdab", Some(1)));
        assert_eq!((ide.editors.move_tab(2, 0), ide.editors.move_tab(0, 3)), (2, 1), "each stays in its group");
        assert_eq!(titles(&ide), "dcab");
        assert_eq!(ide.close_tabs(CloseTabs::All).unwrap(), "Closed 2 tabs; kept 2 pinned tabs");
        assert_eq!((ide.toggle_pin(0), titles(&ide).as_str()), (Some(false), "cd"));
    }

    #[test]
    fn a_tab_is_dragged_past_its_neighbour() {
        let mut ide = ide();
        let (first, second) = (rect_of(&ide, &Target::Tab(0)), rect_of(&ide, &Target::Tab(1)));
        let at = |rect: Rect, share: f32| Point::new(rect.x + rect.w * share, rect.y + 6.0);
        ide.handle_input(InputEvent::MouseDown { position: at(first, 0.3), button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        ide.handle_input(InputEvent::MouseMove { position: at(second, 0.3) });
        assert_eq!(titles(&ide), "abcd", "not half passed yet");
        ide.handle_input(InputEvent::MouseMove { position: at(second, 0.7) });
        assert_eq!((titles(&ide).as_str(), ide.editors.active), ("bacd", Some(1)));
        ide.paint();
        ide.handle_input(InputEvent::MouseUp { position: at(second, 0.7), button: MouseButton::Left });
        ide.handle_input(InputEvent::MouseMove { position: at(first, 0.1) });
        assert_eq!(titles(&ide), "bacd", "let go of");
    }

    #[test]
    fn a_click_on_the_pin_lets_go_of_the_tab() {
        let mut ide = ide();
        ide.toggle_pin(1);
        ide.paint();
        let pin = rect_of(&ide, &Target::TabPin(0));
        let position = Point::new(pin.x + 3.0, pin.y + 3.0);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        assert!(!ide.editors.tabs[0].pinned);
        ide.save_session();
        ide.toggle_pin(3);
        ide.save_session();
        ide.editors = Default::default();
        ide.open_folder("/w").unwrap();
        assert_eq!((titles(&ide).as_str(), ide.editors.tabs[0].pinned, ide.editors.tabs[1].pinned), ("dbac", true, false), "remembered with the project");
    }
}
