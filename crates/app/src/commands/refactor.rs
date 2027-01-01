//! Renaming, its preview, and taking a change of several files back.

use super::lsp::{ask, failure, protocol_position, Query};
use super::text::tab_for;
use crate::ide::Ide;
use crate::refactor::{PlaceShown, Previewed};
use aide_lsp::{LspEvent, Request};
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec, Waiter};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
struct RenameArgs {
    path: Option<String>,
    /// 1-based line of the symbol.
    line: usize,
    /// 1-based column inside the symbol.
    column: usize,
    new_name: String,
    /// Only returns the lines that would change, before and after, and lists them in the Usages tool window (default false).
    #[serde(default)]
    preview: bool,
}

/// What the preview lists.
fn previewed(ide: &Ide) -> Option<Value> {
    let preview = ide.lsp.refactor.preview.as_ref()?;
    let places = |file: &Previewed| file.places.iter().map(|place| place.shown()).collect::<Vec<PlaceShown>>();
    let row = |file: &Previewed| json!({ "path": file.file.path, "included": file.included, "places": places(file) });
    Some(json!({ "title": preview.title, "files": preview.files.iter().map(row).collect::<Vec<Value>>() }))
}

/// Waits until the files are written, or read for a preview.
fn wait_for_files(preview: bool) -> Waiter<Ide> {
    Box::new(move |ide: &mut Ide| {
        if ide.lsp.refactor.is_busy() || ide.editors.moves.is_waiting() {
            return None;
        }

        let outcome = &ide.lsp.refactor.outcome;
        let changed = !(outcome.files.is_empty() && outcome.moved.is_empty());
        let done = if preview { previewed(ide) } else { changed.then(|| json!(outcome)) };
        Some(done.ok_or_else(|| ToolError::failed(&ide.status)))
    })
}

/// Makes the change the server answered with, or looks at it.
fn take_answer(ide: &mut Ide, title: &str, looks_first: bool) -> Result<(), ToolError> {
    match ide.lsp.refactor.answer.take() {
        Some(LspEvent::Edits { pending, files }) => ide.rename_came(&pending, files, (title.to_string(), looks_first)).map_err(ToolError::failed),
        Some(other) => Err(failure(&other)),
        None => Err(ToolError::failed("the language server did not answer")),
    }
}

fn rename(ide: &mut Ide, args: RenameArgs) -> Result<Outcome<Ide>, ToolError> {
    let index = tab_for(ide, args.path.as_deref())?;
    let (path, position) = protocol_position(ide, index, args.line, args.column)?;
    let offset = ide.editors.document(index).map_or(0, |document| position.to_offset(document.rope()));
    let title = ide.rename_title(index, offset, &args.new_name);
    let keep: fn(&mut Ide, LspEvent) -> Result<Value, ToolError> = |ide, event| {
        ide.lsp.refactor.answer = Some(event);
        Ok(Value::Null)
    };
    let query = Query { index, request: Request::Rename, params: aide_lsp::rename(&path, position, &args.new_name), finish: keep };
    let Outcome::Wait(mut answer) = ask(ide, query)? else {
        return Err(ToolError::failed("the language server did not answer"));
    };
    let mut written = wait_for_files(args.preview);
    let mut started = false;
    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
        if !started {
            let made = answer(ide)?.and_then(|_| take_answer(ide, &title, args.preview));
            started = true;

            if let Err(error) = made {
                return Some(Err(error));
            }
        }

        written(ide)
    })))
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("refactor", "Semantic refactorings through the language server.");
    let about = "Renames the symbol at a position in every file that uses it. Files open in a tab are changed there, the others on disk; all are saved except tabs that had unsaved changes. `refactor.undo` takes all of it back.";
    registry.add_outcome(ToolSpec::new("refactor.rename", Level::Edit, about), rename);
    let apply = "Makes the change that a rename with `preview` listed, in the files that are still ticked.";
    registry.add_outcome(ToolSpec::new("refactor.apply_preview", Level::Edit, apply).command("Make the Previewed Changes"), |ide: &mut Ide, _: NoArgs| {
        ide.apply_preview().map_err(ToolError::failed)?;
        Ok(Outcome::Wait(wait_for_files(false)))
    });
    let cancel = "Gives up the change that is being previewed.";
    registry.add(ToolSpec::new("refactor.cancel_preview", Level::Edit, cancel).command("Cancel the Previewed Changes"), |ide: &mut Ide, _: NoArgs| {
        ide.close_preview();
        Ok(())
    });
    let undo = "Takes the last change of several files (a rename, a fix, Replace in Files) back in all of them; the next call makes it again. Files changed since stay as they are and are returned as `failed`.";
    registry.add_outcome(
        ToolSpec::new("refactor.undo", Level::Edit, undo).command("Undo or Redo the Last Change in Several Files"),
        |ide: &mut Ide, _: NoArgs| {
            ide.turn_change().map_err(ToolError::failed)?;
            Ok(Outcome::Wait(wait_for_files(false)))
        },
    );
}
