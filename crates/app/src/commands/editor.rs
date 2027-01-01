use crate::ide::Ide;
use aide_editor::{EditorAction, Motion};
use aide_text::{movement, RopeExt};
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};

const MOTIONS: &[(&str, &str, Motion)] = &[
    ("left", "Left", Motion::Left),
    ("right", "Right", Motion::Right),
    ("up", "Up", Motion::Up),
    ("down", "Down", Motion::Down),
    ("word_left", "Previous Word", Motion::WordLeft),
    ("word_right", "Next Word", Motion::WordRight),
    ("line_start", "Line Start", Motion::LineStart),
    ("line_end", "Line End", Motion::LineEnd),
    ("document_start", "Text Start", Motion::DocumentStart),
    ("document_end", "Text End", Motion::DocumentEnd),
    ("page_up", "Page Up", Motion::PageUp),
    ("page_down", "Page Down", Motion::PageDown),
];

fn simple_actions() -> Vec<(&'static str, &'static str, EditorAction)> {
    vec![
        ("newline", "Start New Line", EditorAction::Newline),
        ("backspace", "Backspace", EditorAction::Backspace),
        ("delete", "Delete", EditorAction::Delete),
        ("delete_word_left", "Delete to Word Start", EditorAction::DeleteWordLeft),
        ("delete_word_right", "Delete to Word End", EditorAction::DeleteWordRight),
        ("tab", "Tab", EditorAction::Tab),
        ("indent", "Indent Selection", EditorAction::Indent),
        ("outdent", "Unindent Selection", EditorAction::Outdent),
        ("select_all", "Select All", EditorAction::SelectAll),
        ("add_cursor_above", "Add Caret Above", EditorAction::AddCursorAbove),
        ("add_cursor_below", "Add Caret Below", EditorAction::AddCursorBelow),
        ("add_next_occurrence", "Add Selection for Next Occurrence", EditorAction::AddNextOccurrence),
        ("select_all_occurrences", "Select All Occurrences", EditorAction::SelectAllOccurrences),
        ("collapse_selections", "Collapse Selections", EditorAction::CollapseSelections),
        ("duplicate_line", "Duplicate Line or Selection", EditorAction::DuplicateLine),
        ("delete_line", "Delete Line", EditorAction::DeleteLine),
        ("move_lines_up", "Move Line Up", EditorAction::MoveLinesUp),
        ("move_lines_down", "Move Line Down", EditorAction::MoveLinesDown),
        ("toggle_line_comment", "Comment with Line Comment", EditorAction::ToggleLineComment),
        ("toggle_block_comment", "Comment with Block Comment", EditorAction::ToggleBlockComment),
        ("start_new_line", "Start New Line Below", EditorAction::StartNewLine),
        ("join_lines", "Join Lines", EditorAction::JoinLines),
        ("sort_lines", "Sort Lines", EditorAction::SortLines),
        ("upper_case", "To Upper Case", EditorAction::ChangeCase { upper: true }),
        ("lower_case", "To Lower Case", EditorAction::ChangeCase { upper: false }),
        ("extend_selection", "Extend Selection", EditorAction::ExtendSelection),
        ("shrink_selection", "Shrink Selection", EditorAction::ShrinkSelection),
        ("fold", "Fold", EditorAction::Fold),
        ("unfold", "Unfold", EditorAction::Unfold),
        ("toggle_fold", "Fold or Unfold", EditorAction::ToggleFold(None)),
        ("fold_all", "Fold All", EditorAction::FoldAll),
        ("unfold_all", "Unfold All", EditorAction::UnfoldAll),
        ("go_to_bracket", "Go to Matching Bracket", EditorAction::GoToBracket),
    ]
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("editor", "Editor tabs, carets and selections, and editing commands on the active editor.");

    for (name, title, motion) in MOTIONS {
        add_action(registry, format!("editor.{name}"), format!("Move Caret: {title}"), EditorAction::Move { motion: *motion, extend: false });
        add_action(registry, format!("editor.select_{name}"), format!("Extend Selection: {title}"), EditorAction::Move { motion: *motion, extend: true });
    }

    for (name, title, action) in simple_actions() {
        add_action(registry, format!("editor.{name}"), title.to_string(), action);
    }

    register_history(registry);
    register_clipboard(registry);
    register_clips(registry);
}

fn register_history(registry: &mut Registry<Ide>) {
    for (name, title, redo) in [("editor.undo", "Undo", false), ("editor.redo", "Redo", true)] {
        let about = format!("{title} in the active editor. When its last step is a change of several files, such as a rename, this goes for all of them.");
        registry.add(ToolSpec::new(name, Level::Edit, about).command(title), move |ide: &mut Ide, _: NoArgs| {
            ide.step_history(redo);
            Ok(())
        });
    }
}

fn add_action(registry: &mut Registry<Ide>, name: String, title: String, action: EditorAction) {
    let description = format!("{title} in the active editor (applies to every caret).");
    let spec = ToolSpec::new(name, Level::Edit, description).command(title);
    registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
        ide.edit(action.clone());
        Ok(())
    });
}

fn register_clipboard(registry: &mut Registry<Ide>) {
    let copy = ToolSpec::new("editor.copy", Level::Edit, "Copies the selections (or the caret's line) to the clipboard.").command("Copy");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| {
        copy_selection(ide);
        Ok(())
    });
    let cut = ToolSpec::new("editor.cut", Level::Edit, "Cuts the selections (or the caret's line) to the clipboard.").command("Cut");
    registry.add(cut, |ide: &mut Ide, _: NoArgs| {
        let whole_line = copy_selection(ide);
        ide.edit(if whole_line { EditorAction::DeleteLine } else { EditorAction::Insert(String::new()) });
        Ok(())
    });
    register_disk_tools(registry);
    let paste = ToolSpec::new("editor.paste", Level::Edit, "Pastes the clipboard at every caret.").command("Paste");
    registry.add(paste, |ide: &mut Ide, _: NoArgs| {
        if let Some(text) = ide.services.clipboard.get() {
            ide.edit(EditorAction::Paste(text.replace("\r\n", "\n")));
        }

        Ok(())
    });
}

#[derive(serde::Deserialize, JsonSchema)]
struct ClipArgs {
    /// Which of the texts of `editor.copied` to paste, 0 being the newest. Left out, the list opens.
    index: Option<usize>,
}

/// What was copied last.
fn register_clips(registry: &mut Registry<Ide>) {
    let paste = "Pastes one of the texts copied last. Without `index` the list opens.";
    registry.add(ToolSpec::new("editor.paste_from_history", Level::Edit, paste).command("Paste from History..."), |ide: &mut Ide, args: ClipArgs| {
        match args.index {
            Some(index) => ide.paste_clip(index),
            None => ide.show_clips(),
        }
        .map_err(ToolError::failed)
    });
    let copied = ToolSpec::new("editor.copied", Level::Read, "The texts copied last in this session, the newest first. They are never written to disk.");
    registry.add(copied, |ide: &mut Ide, _: NoArgs| Ok(serde_json::json!(ide.services.clipboard.recent())));
    let forget = ToolSpec::new("editor.forget_copied", Level::Edit, "Forgets the texts copied last; the clipboard keeps the newest.");
    registry.add(forget.command("Clear Clipboard History"), |ide: &mut Ide, _: NoArgs| {
        ide.services.clipboard.forget();
        Ok(())
    });
}

/// Copies the selected text; returns true when a whole line was copied
/// because nothing was selected.
fn copy_selection(ide: &mut Ide) -> bool {
    let (Some(document), Some(view)) = (ide.editors.active_document(), ide.editors.active_view()) else {
        return false;
    };
    let rope = document.rope();
    let pieces: Vec<String> = view
        .selections
        .items()
        .iter()
        .filter(|selection| !selection.is_empty())
        .map(|selection| rope.slice(selection.start()..selection.end()).to_string())
        .collect();

    if !pieces.is_empty() {
        ide.services.clipboard.set(&pieces.join("\n"));
        return false;
    }

    let line = rope.offset_to_point(view.selections.primary().head).line;
    let range = movement::lines_range(rope, line, line);
    let mut text = rope.slice(range).to_string();

    if !text.ends_with('\n') {
        text.push('\n');
    }

    ide.services.clipboard.set(&text);
    true
}

/// The file of the active tab and whether it was changed outside AIDE.
fn disk_state(ide: &mut Ide) -> serde_json::Value {
    ide.check_disk();
    let path = ide.editors.active_document().and_then(|document| document.path.clone());
    serde_json::json!({ "path": path, "changed_on_disk": ide.changed_on_disk().is_some(), "notice": ide.disk_notice() })
}

fn register_disk_tools(registry: &mut Registry<Ide>) {
    let state = "Looks at the files of the open tabs now and tells whether the file of the active tab was changed outside AIDE.";
    registry.add(ToolSpec::new("editor.disk_state", Level::Read, state), |ide: &mut Ide, _: NoArgs| Ok(disk_state(ide)));
    let reload = "The file of the active tab was changed outside AIDE: gives the tab the text of the file (one undoable edit).";
    registry.add(ToolSpec::new("editor.reload_from_disk", Level::Edit, reload).command("Reload File from Disk"), |ide: &mut Ide, _: NoArgs| {
        ide.reload_changed_file().map_err(aide_tools::ToolError::failed)
    });
    let keep = "The file of the active tab was changed outside AIDE: keeps the text of the tab, which then counts as unsaved.";
    registry.add(ToolSpec::new("editor.keep_my_version", Level::Edit, keep).command("Keep My Version of the File"), |ide: &mut Ide, _: NoArgs| {
        ide.keep_changed_file().map_err(aide_tools::ToolError::failed)
    });
}
