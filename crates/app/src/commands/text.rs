use super::fail;
use super::workspace::resolve_path;
use crate::ide::Ide;
use aide_editor::EditorAction;
use aide_text::{Edit, Point, Rope, RopeExt, Selection, SelectionSet};
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::{Deserialize, Serialize};

/// A position in a text buffer. Both fields are 1-based.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
pub struct Position {
    /// 1-based line number.
    pub line: usize,
    /// 1-based column, counted in characters.
    pub column: usize,
}

impl Position {
    pub fn to_offset(self, rope: &Rope) -> usize {
        rope.point_to_offset(Point::new(self.line.saturating_sub(1), self.column.saturating_sub(1)))
    }

    pub fn from_offset(rope: &Rope, offset: usize) -> Self {
        let point = rope.offset_to_point(offset);
        Self { line: point.line + 1, column: point.column + 1 }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
pub struct Span {
    pub start: Position,
    pub end: Position,
}

#[derive(Deserialize, JsonSchema)]
struct TargetArgs {
    /// File to act on; defaults to the active editor. Opened if needed.
    path: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct OpenArgs {
    path: String,
    /// 1-based line to place the caret on.
    line: Option<usize>,
    /// 1-based column to place the caret on.
    column: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct RangeArgs {
    path: Option<String>,
    range: Span,
}

#[derive(Deserialize, JsonSchema)]
struct ReplaceArgs {
    path: Option<String>,
    range: Span,
    /// Text that replaces the range.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct TextEdit {
    range: Span,
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct ApplyEditsArgs {
    path: Option<String>,
    /// Non-overlapping edits, all expressed against the current text; applied as one undo step.
    edits: Vec<TextEdit>,
}

#[derive(Deserialize, JsonSchema)]
struct InsertArgs {
    /// Text typed at every caret of the active editor (replaces selections).
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct SelectionArgs {
    path: Option<String>,
    /// One entry per caret; `start == end` is a plain caret.
    selections: Vec<Span>,
}

#[derive(Deserialize, JsonSchema)]
struct LineArgs {
    path: Option<String>,
    /// 1-based line to scroll to the top of the view.
    line: usize,
}

#[derive(Serialize)]
struct OpenFile {
    path: Option<String>,
    language: Option<String>,
    dirty: bool,
    active: bool,
    lines: usize,
}

#[derive(Serialize)]
struct SelectionInfo {
    range: Span,
    text: String,
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("text", "Read and change the text of editor buffers (unsaved state included).");
    register_editor_tools(registry);
    register_text_tools(registry);
}

/// Tab index for an optional path argument: the file's tab (opened on
/// demand, without taking over the active tab) or the active tab.
pub(crate) fn tab_for(ide: &mut Ide, path: Option<&str>) -> Result<usize, ToolError> {
    match path {
        Some(path) => {
            let resolved = resolve_path(ide, path);
            let (active, split, focus) = (ide.editors.active, ide.editors.split, ide.focus.clone());
            let index = ide.open_file(&resolved).map_err(fail)?;

            if active.is_some() {
                ide.editors.active = active;
                ide.editors.split = split;
                ide.focus = focus;
            }

            Ok(index)
        }
        None => ide.editors.active.ok_or_else(|| ToolError::failed("no file is open")),
    }
}

fn register_editor_tools(registry: &mut Registry<Ide>) {
    let open = ToolSpec::new("editor.open", Level::Edit, "Opens a file in an editor tab and optionally places the caret.");
    registry.add(open, |ide: &mut Ide, args: OpenArgs| open_at(ide, &args));
    let close = ToolSpec::new("editor.close", Level::Edit, "Closes the tab of a file (or the active tab).");
    registry.add(close, |ide: &mut Ide, args: TargetArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        ide.close_tab(index);
        Ok(())
    });
    let list = ToolSpec::new("editor.list_open", Level::Read, "Lists open editor tabs with language, dirty flag and line count.");
    registry.add(list, |ide: &mut Ide, _: NoArgs| Ok((0..ide.editors.tabs.len()).filter_map(|index| describe_tab(ide, index)).collect::<Vec<_>>()));
    let active = ToolSpec::new("editor.active", Level::Read, "Describes the active editor tab, or null when none is open.");
    registry.add(active, |ide: &mut Ide, _: NoArgs| Ok(ide.editors.active.and_then(|index| describe_tab(ide, index))));
    let get = ToolSpec::new("editor.get_selection", Level::Read, "Returns every selection of an editor with its text; the primary one is first.");
    registry.add(get, |ide: &mut Ide, args: TargetArgs| get_selections(ide, args.path.as_deref()));
    let set = ToolSpec::new("editor.set_selection", Level::Edit, "Replaces the selections (carets) of an editor.");
    registry.add(set, |ide: &mut Ide, args: SelectionArgs| set_selections(ide, &args));
    let scroll = ToolSpec::new("editor.scroll_to", Level::Edit, "Scrolls an editor so a line is at the top of the view.");
    registry.add(scroll, |ide: &mut Ide, args: LineArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let (document, view) = ide.editors.pair_mut(index).ok_or_else(|| ToolError::failed("no such tab"))?;
        view.scroll_line = args.line.saturating_sub(1);
        view.clamp_scroll(document.rope());
        Ok(())
    });
}

fn open_at(ide: &mut Ide, args: &OpenArgs) -> Result<String, ToolError> {
    let path = resolve_path(ide, &args.path);
    let index = ide.open_file(&path).map_err(fail)?;

    if let (Some(line), Some((document, view))) = (args.line, ide.editors.pair_mut(index)) {
        let position = Position { line, column: args.column.unwrap_or(1) };
        view.selections = SelectionSet::single(Selection::cursor(position.to_offset(document.rope())));
        view.reveal_cursor(document.rope());
    }

    Ok(path)
}

fn describe_tab(ide: &Ide, index: usize) -> Option<OpenFile> {
    let document = ide.editors.document(index)?;
    Some(OpenFile {
        path: document.path.clone(),
        language: document.language.clone(),
        dirty: document.buffer().is_dirty(),
        active: ide.editors.active == Some(index),
        lines: document.rope().line_count(),
    })
}

fn get_selections(ide: &mut Ide, path: Option<&str>) -> Result<Vec<SelectionInfo>, ToolError> {
    let index = tab_for(ide, path)?;
    let (document, view) = ide.editors.pair_mut(index).ok_or_else(|| ToolError::failed("no such tab"))?;
    let rope = document.rope();
    let primary = view.selections.primary();
    let mut items: Vec<Selection> = view.selections.items().to_vec();
    items.sort_by_key(|selection| *selection != primary);

    Ok(items
        .iter()
        .map(|selection| SelectionInfo {
            range: Span { start: Position::from_offset(rope, selection.start()), end: Position::from_offset(rope, selection.end()) },
            text: rope.slice(selection.start()..selection.end()).to_string(),
        })
        .collect())
}

fn set_selections(ide: &mut Ide, args: &SelectionArgs) -> Result<(), ToolError> {
    let index = tab_for(ide, args.path.as_deref())?;
    let (document, view) = ide.editors.pair_mut(index).ok_or_else(|| ToolError::failed("no such tab"))?;
    let rope = document.rope();
    let items = args.selections.iter().map(|span| Selection::new(span.start.to_offset(rope), span.end.to_offset(rope))).collect();
    view.selections = SelectionSet::from_vec(items);
    view.reveal_cursor(rope);
    document.break_undo_group();
    Ok(())
}

fn register_text_tools(registry: &mut Registry<Ide>) {
    let get_text = ToolSpec::new("text.get_text", Level::Read, "Returns the full text of an editor buffer, including unsaved changes.");
    registry.add(get_text, |ide: &mut Ide, args: TargetArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        Ok(ide.editors.document(index).map(|document| document.buffer().text()).unwrap_or_default())
    });
    let get_range = ToolSpec::new("text.get_range", Level::Read, "Returns the text inside a range of an editor buffer.");
    registry.add(get_range, |ide: &mut Ide, args: RangeArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        let rope = ide.editors.document(index).map(|document| document.rope().clone()).unwrap_or_default();
        let (start, end) = ordered(args.range, &rope);
        Ok(rope.slice(start..end).to_string())
    });
    let insert = ToolSpec::new("text.insert", Level::Edit, "Types text at every caret of the active editor, as the keyboard would (no auto-pairs).");
    registry.add(insert, |ide: &mut Ide, args: InsertArgs| {
        ide.editors.active.ok_or_else(|| ToolError::failed("no file is open"))?;
        ide.edit(EditorAction::Paste(args.text));
        Ok(())
    });
    let replace = ToolSpec::new("text.replace_range", Level::Edit, "Replaces a range of an editor buffer with new text (one undo step).");
    registry.add(replace, |ide: &mut Ide, args: ReplaceArgs| apply_edits(ide, args.path.as_deref(), vec![TextEdit { range: args.range, text: args.text }]));
    let apply = ToolSpec::new("text.apply_edits", Level::Edit, "Applies several non-overlapping edits to an editor buffer atomically.");
    registry.add(apply, |ide: &mut Ide, args: ApplyEditsArgs| apply_edits(ide, args.path.as_deref(), args.edits));
    let save = ToolSpec::new("text.save", Level::Edit, "Saves an editor buffer to disk.");
    registry.add(save, |ide: &mut Ide, args: TargetArgs| {
        let index = tab_for(ide, args.path.as_deref())?;
        ide.save_tab(index).map_err(fail)
    });
    let save_all = ToolSpec::new("text.save_all", Level::Edit, "Saves every modified editor buffer; returns how many were written.");
    registry.add(save_all, |ide: &mut Ide, _: NoArgs| super::file::save_all_tabs(ide));
}

fn ordered(span: Span, rope: &Rope) -> (usize, usize) {
    let (a, b) = (span.start.to_offset(rope), span.end.to_offset(rope));
    (a.min(b), a.max(b))
}

/// Applies edits to a buffer as one transaction; returns the new version.
fn apply_edits(ide: &mut Ide, path: Option<&str>, edits: Vec<TextEdit>) -> Result<u64, ToolError> {
    let index = tab_for(ide, path)?;
    let rope = ide.editors.document(index).ok_or_else(|| ToolError::failed("no such tab"))?.rope().clone();
    let edits = edits
        .into_iter()
        .map(|edit| {
            let (start, end) = ordered(edit.range, &rope);
            Edit::new(start, end, edit.text.replace("\r\n", "\n"))
        })
        .collect();
    ide.apply_edits_to_tab(index, edits).map_err(fail)
}
