use super::window::toggle_tool_window;
use crate::ide::Ide;
use crate::util::base64_encode;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use aide_ui::{InputEvent, Key, KeyPress, Modifiers, MouseButton, Point, Stroke};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("ui", "Drive and inspect the window: layout, widget tree, screenshots, clicks and key presses.");
    registry.toolset("commands", "List and execute any command of the command palette.");
    register_inspection(registry);
    register_input(registry);
    register_commands(registry);
}

#[derive(Deserialize, JsonSchema)]
struct ScreenshotArgs {
    /// When set, the PNG is written to this path instead of being returned inline.
    path: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct WindowArgs {
    /// Tool window id, e.g. `project`.
    id: String,
}

#[derive(Serialize)]
struct NodeInfo {
    role: String,
    label: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn register_inspection(registry: &mut Registry<Ide>) {
    let screenshot = ToolSpec::new("ui.screenshot", Level::Read, "Captures the window as a PNG image (inline, or saved to `path`).");
    registry.add_outcome(screenshot, |ide: &mut Ide, args: ScreenshotArgs| Ok(screenshot_outcome(ide, args.path)));
    let layout = ToolSpec::new("ui.layout", Level::Read, "Window size, focus, docked tool windows, tabs and popup state.");
    registry.add(layout, |ide: &mut Ide, _: NoArgs| Ok(layout_json(ide)));
    let tree = ToolSpec::new("ui.widget_tree", Level::Read, "Lists the visible widgets with role, label and bounds in logical pixels.");
    registry.add(tree, |ide: &mut Ide, _: NoArgs| {
        ide.paint_whole();
        Ok(ide.scene.nodes.iter().map(node_info).collect::<Vec<_>>())
    });
    let open = ToolSpec::new("ui.open_tool_window", Level::Edit, "Shows a docked tool window.");
    registry.add(open, |ide: &mut Ide, args: WindowArgs| set_tool_window(ide, &args.id, true));
    let close = ToolSpec::new("ui.close_tool_window", Level::Edit, "Hides a docked tool window.");
    registry.add(close, |ide: &mut Ide, args: WindowArgs| set_tool_window(ide, &args.id, false));
    let notifications = ToolSpec::new("ui.notifications", Level::Read, "Returns the current status bar message.");
    registry.add(notifications, |ide: &mut Ide, _: NoArgs| Ok(ide.status.clone()));
    let theme = ToolSpec::new("ui.theme", Level::Read, "Returns the active colour theme.");
    registry.add(theme, |ide: &mut Ide, _: NoArgs| Ok(ide.theme.clone()));
}

fn node_info(node: &aide_ui::SemanticNode) -> NodeInfo {
    NodeInfo { role: node.role.clone(), label: node.label.clone(), x: node.rect.x, y: node.rect.y, width: node.rect.w, height: node.rect.h }
}

fn set_tool_window(ide: &mut Ide, id: &str, visible: bool) -> Result<(), ToolError> {
    if ide.dock.side_of(id).is_none() {
        return Err(ToolError::failed(format!("unknown tool window `{id}`")));
    }

    if ide.dock.is_visible(id) != visible {
        toggle_tool_window(ide, id);
    }

    Ok(())
}

fn layout_json(ide: &Ide) -> Value {
    let tabs: Vec<String> = (0..ide.editors.tabs.len()).map(|index| ide.editors.title(index)).collect();
    let area = |side| {
        let area = ide.dock.area(side);
        json!({ "windows": area.windows, "visible": area.visible(), "size": area.size })
    };

    json!({
        "width": ide.size.x,
        "height": ide.size.y,
        "focus": format!("{:?}", ide.focus),
        "tabs": tabs,
        "active_tab": ide.editors.active,
        "left": area(aide_ui::DockSide::Left),
        "right": area(aide_ui::DockSide::Right),
        "bottom": area(aide_ui::DockSide::Bottom),
        "distraction_free": ide.dock.is_distraction_free(),
        "popup": ide.popup.as_ref().map(|popup| json!({ "title": popup.title(), "query": popup.query.as_str(), "rows": popup.items.len() })),
    })
}

/// Asks the host for a frame capture and waits for it without blocking.
fn screenshot_outcome(ide: &mut Ide, path: Option<String>) -> Outcome<Ide> {
    let slot: Rc<RefCell<Option<crate::ide::Capture>>> = Rc::new(RefCell::new(None));
    let writer = slot.clone();
    ide.screenshot_waiters.push(Box::new(move |result| *writer.borrow_mut() = Some(result)));
    ide.request_redraw();

    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let png = slot.borrow_mut().take()?;
        Some(png.map_err(ToolError::Failed).and_then(|png| finish_screenshot(ide, png, path.as_deref())))
    }))
}

fn finish_screenshot(ide: &mut Ide, png: Vec<u8>, path: Option<&str>) -> Result<Value, ToolError> {
    match path {
        Some(path) => {
            ide.services.fs.write(path, &png).map_err(super::fail)?;
            Ok(json!({ "path": path, "bytes": png.len() }))
        }
        None => Ok(json!({ "type": "image", "mimeType": "image/png", "data": base64_encode(&png) })),
    }
}

#[derive(Deserialize, JsonSchema)]
struct ClickArgs {
    /// Horizontal position in logical pixels from the window's left edge.
    x: f32,
    /// Vertical position in logical pixels from the window's top edge.
    y: f32,
    /// `left` (default), `right` or `middle`.
    button: Option<String>,
    /// 1 for a click (default), 2 for a double click, 3 for a triple click.
    clicks: Option<u8>,
    /// Modifiers held during the click, e.g. `ctrl+shift`.
    modifiers: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct MoveArgs {
    x: f32,
    y: f32,
    /// Modifiers held from now on, e.g. `ctrl`; none by default.
    modifiers: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct KeysArgs {
    /// Space-separated key strokes, e.g. `ctrl+shift+n` or `down down enter`. `shift shift` is Search Everywhere.
    keys: String,
}

#[derive(Deserialize, JsonSchema)]
struct TypeArgs {
    /// Text typed one character at a time into whatever has focus (popup or editor).
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct ScrollArgs {
    x: f32,
    y: f32,
    /// Lines to scroll; positive scrolls down.
    lines: f32,
}

#[derive(Deserialize, JsonSchema)]
struct DragArgs {
    /// Where the left button goes down.
    x: f32,
    y: f32,
    /// Where the mouse is moved to with the button held.
    to_x: f32,
    to_y: f32,
    /// `false` keeps the button held after the move (default: released).
    release: Option<bool>,
}

/// Presses the left button, moves the mouse and lets go: moves dialogs
/// and popups by their title, resizes panels, selects text.
fn drag(ide: &mut Ide, args: &DragArgs) {
    let (from, to) = (Point::new(args.x, args.y), Point::new(args.to_x, args.to_y));
    ide.paint_whole();
    ide.handle_input(InputEvent::MouseDown { position: from, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
    ide.handle_input(InputEvent::MouseMove { position: to });

    if args.release != Some(false) {
        ide.handle_input(InputEvent::MouseUp { position: to, button: MouseButton::Left });
    }

    ide.request_redraw();
}

fn register_input(registry: &mut Registry<Ide>) {
    let dragging = ToolSpec::new("ui.drag", Level::Edit, "Drags with the left mouse button from one window position to another, exactly as the mouse would.");
    registry.add(dragging, |ide: &mut Ide, args: DragArgs| {
        drag(ide, &args);
        Ok(())
    });
    let click = ToolSpec::new("ui.click", Level::Edit, "Clicks at a window position, exactly as the mouse would.");
    registry.add(click, |ide: &mut Ide, args: ClickArgs| click_at(ide, &args));
    let hover = ToolSpec::new("ui.move_mouse", Level::Edit, "Moves the mouse to a window position without clicking; the widget under it is highlighted.");
    registry.add(hover, |ide: &mut Ide, args: MoveArgs| {
        ide.paint_whole();
        let held = args.modifiers.as_deref().map_or(Ok(Modifiers::NONE), parse_modifiers)?;
        ide.handle_input(InputEvent::Modifiers(held));
        ide.handle_input(InputEvent::MouseMove { position: Point::new(args.x, args.y) });
        Ok(())
    });
    let keys = ToolSpec::new("ui.type_keys", Level::Edit, "Presses key strokes through the keymap, exactly as the keyboard would.");
    registry.add(keys, |ide: &mut Ide, args: KeysArgs| press_keys(ide, &args.keys));
    let text = ToolSpec::new("ui.type_text", Level::Edit, "Types literal text into the focused widget, one key press per character.");
    registry.add(text, |ide: &mut Ide, args: TypeArgs| {
        for c in args.text.chars() {
            ide.handle_input(InputEvent::Key(char_press(c)));
        }

        Ok(())
    });
    let scroll = ToolSpec::new("ui.scroll", Level::Edit, "Scrolls the widget under a window position by a number of lines.");
    registry.add(scroll, |ide: &mut Ide, args: ScrollArgs| {
        ide.handle_input(InputEvent::Scroll { position: Point::new(args.x, args.y), dx: 0.0, dy: args.lines });
        Ok(())
    });
}

fn click_at(ide: &mut Ide, args: &ClickArgs) -> Result<(), ToolError> {
    let button = match args.button.as_deref() {
        None | Some("left") => MouseButton::Left,
        Some("right") => MouseButton::Right,
        Some("middle") => MouseButton::Middle,
        Some(other) => return Err(ToolError::failed(format!("unknown button `{other}`"))),
    };
    let modifiers = match &args.modifiers {
        Some(text) => parse_modifiers(text)?,
        None => Modifiers::NONE,
    };
    let position = Point::new(args.x, args.y);
    ide.paint_whole();
    ide.handle_input(InputEvent::MouseDown { position, button, clicks: args.clicks.unwrap_or(1), modifiers });
    ide.handle_input(InputEvent::MouseUp { position, button });
    Ok(())
}

fn parse_modifiers(text: &str) -> Result<Modifiers, ToolError> {
    match Stroke::parse(&format!("{text}+a")).map_err(super::fail)? {
        Stroke::Key { modifiers, .. } => Ok(modifiers),
        Stroke::DoubleShift => Ok(Modifiers::NONE),
    }
}

fn press_keys(ide: &mut Ide, keys: &str) -> Result<(), ToolError> {
    if keys.trim().eq_ignore_ascii_case("shift shift") {
        ide.handle_input(InputEvent::ShiftTap);
        ide.handle_input(InputEvent::ShiftTap);
        return Ok(());
    }

    for token in keys.split_whitespace() {
        let Stroke::Key { key, modifiers } = Stroke::parse(token).map_err(super::fail)? else {
            continue;
        };
        let text = match key {
            Key::Char(c) if !modifiers.is_command() => Some(typed(c, modifiers.shift)),
            Key::Space if !modifiers.is_command() => Some(" ".to_string()),
            _ => None,
        };
        ide.handle_input(InputEvent::Key(KeyPress { key, modifiers, text }));
    }

    Ok(())
}

fn typed(c: char, shift: bool) -> String {
    if shift {
        return c.to_uppercase().collect();
    }

    c.to_string()
}

fn char_press(c: char) -> KeyPress {
    match c {
        '\n' => KeyPress { key: Key::Enter, modifiers: Modifiers::NONE, text: None },
        '\t' => KeyPress { key: Key::Tab, modifiers: Modifiers::NONE, text: None },
        ' ' => KeyPress { key: Key::Space, modifiers: Modifiers::NONE, text: Some(" ".into()) },
        _ => {
            let modifiers = Modifiers { shift: c.is_uppercase(), ..Modifiers::NONE };
            KeyPress { key: Key::Char(c.to_lowercase().next().unwrap_or(c)), modifiers, text: Some(c.to_string()) }
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct ExecuteArgs {
    /// Command id as returned by `commands.list`, e.g. `editor.duplicate_line`.
    command: String,
}

#[derive(Serialize)]
struct CommandInfo {
    id: String,
    title: String,
    keys: Option<String>,
}

fn register_commands(registry: &mut Registry<Ide>) {
    let list = ToolSpec::new("commands.list", Level::Read, "Lists every command palette entry with its id, title and shortcut.");
    registry.add(list, |ide: &mut Ide, _: NoArgs| {
        let builtin = ide.registry().commands().map(|info| (info.title.clone().unwrap_or_default(), info.name.clone())).collect::<Vec<_>>();
        let plugins = ide.plugins.commands().into_iter().map(|(title, _, id)| (title, id));
        Ok(builtin.into_iter().chain(plugins).map(|(title, id)| CommandInfo { keys: ide.keymap.keys_for(&id), id, title }).collect::<Vec<_>>())
    });
    let execute = ToolSpec::new("commands.execute", Level::Execute, "Runs a command palette entry by id.");
    registry.add(execute, |ide: &mut Ide, args: ExecuteArgs| {
        let is_plugin = args.command.starts_with(crate::plugins::COMMAND_PREFIX);

        if !is_plugin && ide.registry().get(&args.command).is_none_or(|info| info.title.is_none()) {
            return Err(ToolError::failed(format!("`{}` is not a palette command", args.command)));
        }

        ide.run_command(&args.command, Value::Null)
    });
}
