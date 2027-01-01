use super::*;
use crate::ide::Focus;
use crate::popup::PopupMode;
use crate::services::test_services;
use aide_lsp::{LspPosition, LspRange, TextEdit};
use aide_ui::{InputEvent, Key, KeyPress, Modifiers, MouseButton, Point};
use aide_workspace::MemoryFs;

const TITLE: &str = "Rename area to size";

/// Two open files, one of them with unsaved text, and one on disk.
fn ide() -> Ide {
    let fs = MemoryFs::new()
        .with_file("/w/a.rs", "fn area() {}\n")
        .with_file("/w/b.rs", "use area;\n")
        .with_file("/w/sub/c.rs", "// one\r\n\tarea(); area();\r\n")
        .with_file("/w/other.rs", "nothing\n");
    let mut ide = Ide::new(test_services(fs));
    ide.open_folder("/w").unwrap();
    ide.open_file("/w/b.rs").unwrap();
    ide.apply_edits_to_tab(0, vec![aide_text::Edit::insert(0, "// mine\n")]).unwrap();
    ide.open_file("/w/a.rs").unwrap();
    ide
}

fn edit(line: usize, start: usize) -> TextEdit {
    let at = |character| LspPosition { line, character };
    TextEdit { range: LspRange { start: at(start), end: at(start + 4) }, text: "size".into() }
}

fn edits() -> Vec<FileEdits> {
    vec![FileEdits::new("/w/a.rs", vec![edit(0, 3)]), FileEdits::new("/w/b.rs", vec![edit(1, 4)]), FileEdits::new("/w/sub/c.rs", vec![edit(1, 9), edit(1, 1)])]
}

fn orders() -> Vec<Order> {
    edits().into_iter().map(Order::new).collect()
}

fn on_disk(ide: &Ide, path: &str) -> String {
    ide.services.fs.read_to_string(path).unwrap()
}

fn in_tab(ide: &Ide, path: &str) -> String {
    ide.rope_of(path).unwrap().to_string()
}

fn change(ide: &mut Ide) {
    ide.change_files(TITLE, orders()).unwrap();
    ide.tick();
}

fn command(ide: &mut Ide, name: &str) {
    ide.run_command(name, serde_json::Value::Null).unwrap();
    ide.tick();
}

fn press(ide: &mut Ide, key: Key, modifiers: Modifiers) {
    ide.dispatch_input(InputEvent::Key(KeyPress { key, modifiers, text: None }));
    ide.tick();
}

fn renamed(ide: &Ide) -> bool {
    on_disk(ide, "/w/a.rs") == "fn size() {}\n"
        && in_tab(ide, "/w/b.rs") == "// mine\nuse size;\n"
        && on_disk(ide, "/w/sub/c.rs") == "// one\r\n\tsize(); size();\r\n"
}

fn as_before(ide: &Ide) -> bool {
    on_disk(ide, "/w/a.rs") == "fn area() {}\n"
        && in_tab(ide, "/w/b.rs") == "// mine\nuse area;\n"
        && on_disk(ide, "/w/sub/c.rs") == "// one\r\n\tarea(); area();\r\n"
}

#[test]
fn one_undo_takes_a_rename_in_several_files_back() {
    let mut ide = ide();
    change(&mut ide);
    assert!(renamed(&ide), "{}", ide.status);
    assert_eq!(ide.editors.tabs.len(), 2, "no tabs for the other files");
    assert_eq!(on_disk(&ide, "/w/b.rs"), "use area;\n", "what was not saved before stays unsaved");
    assert_eq!(ide.status, "Rename area to size: 4 places in 3 files. Undo takes all of it back");
    command(&mut ide, "editor.undo");
    assert!(as_before(&ide), "{}", ide.status);
    assert!(ide.status.starts_with("Took back in 3 files: Rename area to size"), "{}", ide.status);
    command(&mut ide, "editor.redo");
    assert!(renamed(&ide), "{}", ide.status);
    ide.edit(aide_editor::EditorAction::Insert("x".into()));
    command(&mut ide, "editor.undo");
    assert!(renamed(&ide), "a later edit of this tab comes first");
    command(&mut ide, "editor.undo");
    assert!(as_before(&ide), "{}", ide.status);
}

#[test]
fn a_file_opened_afterwards_belongs_to_the_change() {
    let mut ide = ide();
    change(&mut ide);
    ide.open_file("/w/sub/c.rs").unwrap();
    command(&mut ide, "editor.undo");
    assert!(as_before(&ide), "{}", ide.status);
    assert!(ide.editors.active_document().is_some_and(|document| !document.buffer().is_dirty() && document.buffer().undo_step().is_none()));
    command(&mut ide, "editor.redo");
    assert!(renamed(&ide), "{}", ide.status);
    ide.open_file("/w/other.rs").unwrap();
    command(&mut ide, "editor.undo");
    assert!(renamed(&ide), "a file the change is not in has an undo of its own");
}

#[test]
fn a_file_changed_since_stays_as_it_is() {
    let mut ide = ide();
    change(&mut ide);
    ide.services.fs.write("/w/sub/c.rs", b"new text\n").unwrap();
    command(&mut ide, "refactor.undo");
    assert_eq!((on_disk(&ide, "/w/a.rs").as_str(), on_disk(&ide, "/w/sub/c.rs").as_str()), ("fn area() {}\n", "new text\n"));
    assert!(ide.status.ends_with("; 1 file left as before (c.rs: it was changed since)"), "{}", ide.status);
    assert_eq!(ide.lsp.refactor.outcome.failed.len(), 1);
    command(&mut ide, "refactor.undo");
    assert_eq!(ide.lsp.refactor.outcome.files.len(), 2, "the next call makes the rest again");
}

#[test]
fn nothing_changes_when_one_file_cannot_be() {
    let mut ide = ide();
    let missing = Order::new(FileEdits::new("/w/gone.rs", vec![edit(0, 0)]));
    ide.change_files(TITLE, orders().into_iter().chain([missing]).collect()).unwrap();
    ide.tick();
    assert!(as_before(&ide) && ide.status.starts_with("Nothing was changed: /w/gone.rs"), "{}", ide.status);
    assert!(ide.turn_change().is_err() && ide.lsp.refactor.outcome.files.is_empty());
}

#[test]
fn a_change_of_one_open_file_is_an_edit_like_any_other() {
    let mut ide = ide();
    ide.change_files(TITLE, vec![Order::new(edits().remove(0))]).unwrap();
    assert_eq!((in_tab(&ide, "/w/a.rs").as_str(), on_disk(&ide, "/w/a.rs").as_str()), ("fn size() {}\n", "fn area() {}\n"));
    assert!(!ide.lsp.refactor.outcome.files[0].saved && ide.turn_change().is_err());
    command(&mut ide, "editor.undo");
    assert!(as_before(&ide));
}

#[test]
fn files_that_are_made_go_again_with_an_undo() {
    let mut ide = ide();
    let start = LspPosition { line: 0, character: 0 };
    let text = TextEdit { range: LspRange { start, end: start }, text: "pub fn x() {}\n".into() };
    let made = FileEdits { fate: Fate::IsNew, ..FileEdits::new("/w/new/x.rs", vec![text]) };
    ide.change_files("Extract module to file", vec![Order::new(made.clone()), orders().remove(0)]).unwrap();
    ide.tick();
    assert_eq!((on_disk(&ide, "/w/new/x.rs").as_str(), on_disk(&ide, "/w/a.rs").as_str()), ("pub fn x() {}\n", "fn size() {}\n"));
    assert!(ide.workspace.as_ref().unwrap().index.contains("/w/new/x.rs"));
    ide.change_files("Again", vec![Order::new(made)]).unwrap();
    ide.tick();
    assert!(ide.status.ends_with("there is a file of that name already"), "{}", ide.status);
    ide.open_file("/w/new/x.rs").unwrap();
    command(&mut ide, "refactor.undo");
    assert!(!ide.services.fs.exists("/w/new/x.rs") && ide.editors.find_path("/w/new/x.rs").is_none());
    assert_eq!(on_disk(&ide, "/w/a.rs"), "fn area() {}\n");
    command(&mut ide, "refactor.undo");
    assert_eq!(on_disk(&ide, "/w/new/x.rs"), "pub fn x() {}\n");
}

#[test]
fn a_module_moves_with_its_name() {
    let mut ide = ide();
    let moves = FileEdits { fate: Fate::MovesTo("/w/sub/d.rs".into()), ..FileEdits::new("/w/sub/c.rs", Vec::new()) };
    assert!(ide.look_at(TITLE.into(), vec![moves.clone()]).is_err(), "it cannot be listed first");
    ide.services.fs.write("/w/sub/mod.rs", b"mod c;\n").unwrap();
    ide.open_file("/w/sub/mod.rs").unwrap();
    ide.change_files(TITLE, vec![Order::new(moves)]).unwrap();
    ide.tick();
    assert!(ide.services.fs.is_file("/w/sub/d.rs") && !ide.services.fs.exists("/w/sub/c.rs"));
    assert_eq!((on_disk(&ide, "/w/sub/mod.rs").as_str(), on_disk(&ide, "/w/b.rs").as_str()), ("mod d;\n", "use area;\n"), "only what was changed is saved");
    assert_eq!(ide.lsp.refactor.outcome.moved, vec![MovedFile { from: "/w/sub/c.rs".into(), to: "/w/sub/d.rs".into() }]);
}

fn click(ide: &mut Ide, role: &str, label: &str) {
    let node = ide.scene.nodes.iter().find(|node| node.role == role && node.label == label).unwrap_or_else(|| panic!("no {role} {label}"));
    let position = Point::new(node.rect.x + node.rect.w / 2.0, node.rect.y + node.rect.h / 2.0);
    ide.dispatch_input(InputEvent::MouseMove { position });
    ide.dispatch_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
    ide.dispatch_input(InputEvent::MouseUp { position, button: MouseButton::Left });
    ide.tick();
}

fn preview(ide: &mut Ide) {
    ide.look_at(TITLE.into(), edits()).unwrap();
    ide.tick();
}

#[test]
fn a_preview_lists_the_lines_and_leaves_files_out() {
    let mut ide = ide();
    preview(&mut ide);
    assert!(as_before(&ide) && ide.focus == Focus::Panel("usages".into()));
    let lines: Vec<String> = ide.panel_lines("usages", 0, 9).into_iter().map(|line| line.text).collect();
    let expected = [
        "a.rs  (1 line)",
        "     1  fn area\u{2192}size() {}",
        "b.rs  (1 line)",
        "     2  use area\u{2192}size;",
        "sub/c.rs  (1 line)",
        "     2  area\u{2192}size(); area\u{2192}size();",
    ];
    assert_eq!((lines.iter().map(String::as_str).collect::<Vec<_>>(), ide.panel_len("usages")), (expected.to_vec(), 6));
    let shown = serde_json::to_value(ide.lsp.refactor.preview.as_ref().unwrap().files[2].places[0].shown()).unwrap();
    assert_eq!(shown, serde_json::json!({ "line": 2, "before": "area(); area();", "after": "size(); size();" }));
    press(&mut ide, Key::Down, Modifiers::NONE);
    press(&mut ide, Key::Space, Modifiers::NONE);
    assert_eq!(ide.lsp.refactor.preview.as_ref().unwrap().included(), 2);
    press(&mut ide, Key::Enter, Modifiers::CTRL);
    assert_eq!((on_disk(&ide, "/w/a.rs").as_str(), in_tab(&ide, "/w/b.rs").as_str()), ("fn area() {}\n", "// mine\nuse size;\n"));
    assert!(ide.lsp.refactor.preview.is_none() && ide.focus == Focus::Editor, "{}", ide.status);
}

#[test]
fn the_list_can_be_used_with_the_mouse() {
    let mut ide = ide();
    preview(&mut ide);
    ide.paint();
    click(&mut ide, "checkbox", "/w/sub/c.rs");
    ide.paint();
    click(&mut ide, "button", "Rename in 2 Files");
    assert!(on_disk(&ide, "/w/sub/c.rs").contains("area") && on_disk(&ide, "/w/a.rs").contains("size"), "{}", ide.status);
    preview(&mut ide);
    assert!(ide.lsp.refactor.preview.is_none() || ide.status.contains("lines"), "{}", ide.status);
}

#[test]
fn a_preview_is_not_made_over_newer_text() {
    let mut ide = ide();
    preview(&mut ide);
    ide.services.fs.write("/w/sub/c.rs", b"// another\r\n\tarea(); area();\r\n").unwrap();
    command(&mut ide, "refactor.apply_preview");
    assert!(ide.status.contains("c.rs: it was changed since"), "{}", ide.status);
    assert_eq!(on_disk(&ide, "/w/a.rs"), "fn area() {}\n");
    preview(&mut ide);
    command(&mut ide, "refactor.cancel_preview");
    assert!(ide.lsp.refactor.preview.is_none() && ide.apply_preview().is_err());
}

#[test]
fn the_prompt_asks_for_a_list_with_shift() {
    let mut ide = ide();
    let answer = |ide: &mut Ide, looks_first| {
        ide.rename_asked(7, TITLE.into(), looks_first);
        let pending = Pending { id: 7, request: Request::Rename, path: "/w/a.rs".into(), version: 0 };
        ide.server_edits_came(&pending, edits()).unwrap();
        ide.tick();
    };
    answer(&mut ide, true);
    assert!(as_before(&ide) && ide.lsp.refactor.preview.is_some());
    answer(&mut ide, false);
    assert!(renamed(&ide), "{}", ide.status);
    assert_eq!(ide.rename_title(1, 4, "width"), "Rename size to width");
    let (title, hint) = PopupMode::Rename.hints();
    assert!(title == "New name" && hint.contains("Shift+Enter"));
}

#[test]
fn very_long_lines_are_cut() {
    let text = Rope::from_str(&format!("{}area{}\n", "x".repeat(5000), "y".repeat(5000)));
    let places = preview::places_of(&text, &edits_in(&text, &FileEdits::new("/w/a", vec![edit(0, 5000)]), LineEnding::Lf));
    let [Piece::Same(before), Piece::Replaced { old, new }, Piece::Same(after)] = places[0].pieces.as_slice() else {
        panic!("{places:?}");
    };
    assert_eq!((before.chars().count(), old.as_str(), new.as_str(), after.len()), (101, "area", "size", 300));
}
