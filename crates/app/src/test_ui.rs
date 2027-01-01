//! What tests do as a user or an agent does it: press keys, click on
//! what is painted, call tools.

use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{InputEvent, Key, KeyPress, Modifiers, MouseButton, Point};
use serde_json::Value;

/// Presses a key and lets the IDE work on it.
pub(crate) fn press_with(ide: &mut Ide, key: Key, modifiers: Modifiers) {
    ide.dispatch_input(InputEvent::Key(KeyPress { key, modifiers, text: None }));
    ide.tick();
    ide.paint();
}

pub(crate) fn press(ide: &mut Ide, key: Key) {
    press_with(ide, key, Modifiers::NONE);
}

/// The middle of what is painted for `target`.
pub(crate) fn middle(ide: &Ide, target: &Target) -> Point {
    let hit = ide.scene.hits.iter().rev().find(|hit| hit.target == *target).unwrap_or_else(|| panic!("{target:?} is not painted"));
    Point::new(hit.rect.x + hit.rect.w / 2.0, hit.rect.y + hit.rect.h / 2.0)
}

pub(crate) fn click(ide: &mut Ide, target: Target, clicks: u8) {
    let position = middle(ide, &target);
    ide.dispatch_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks, modifiers: Modifiers::NONE });
    ide.dispatch_input(InputEvent::MouseUp { position, button: MouseButton::Left });
    ide.tick();
    ide.paint();
}

/// What is painted of the widgets whose role starts with `role`:
/// `test a::adds (passed)`.
pub(crate) fn painted(ide: &Ide, role: &str) -> Vec<String> {
    ide.scene.nodes.iter().filter(|node| node.role.starts_with(role)).map(|node| format!("{} {}", node.role, node.label)).collect()
}

/// Calls a tool as an agent does, and returns its answer.
pub(crate) fn call(ide: &mut Ide, tool: &str, arguments: Value) -> Result<Value, String> {
    let (sender, answer) = std::sync::mpsc::channel();
    ide.call_tool(tool, arguments, Box::new(move |result| drop(sender.send(result.map_err(|error| error.to_string())))));
    ide.tick();
    answer.try_recv().expect("an answer")
}
