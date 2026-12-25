//! Line endings and indentation of the active file.

use crate::ide::Ide;
use aide_text::LineEnding;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_workspace::{Indent, IndentStyle};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct EndingArgs {
    /// `LF` or `CRLF`.
    ending: String,
}

#[derive(Deserialize, JsonSchema)]
struct IndentArgs {
    /// `spaces` or `tabs`.
    style: String,
    /// Columns of one step, 1 to 16; the present ones by default.
    width: Option<usize>,
}

fn indent_of(ide: &Ide, args: &IndentArgs) -> Result<Indent, ToolError> {
    let style = match args.style.trim().to_ascii_lowercase().as_str() {
        "spaces" => IndentStyle::Spaces,
        "tabs" => IndentStyle::Tabs,
        other => return Err(ToolError::failed(format!("unknown style `{other}`: use `spaces` or `tabs`"))),
    };
    let width = args.width.or(ide.editors.active_document().map(|document| document.settings.indent_width)).unwrap_or(4);

    match (1..=16).contains(&width) {
        true => Ok(Indent { style, width }),
        false => Err(ToolError::failed("the width must be from 1 to 16")),
    }
}

pub fn register(registry: &mut Registry<Ide>) {
    let menu = "Opens the list of line endings for the active file (interactive).";
    registry.add(ToolSpec::new("file.select_line_ending", Level::Edit, menu).command("Select Line Endings..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_line_ending_menu();
        Ok(())
    });
    let set = "Ends the lines of the active file with LF or CRLF from the next saving on.";
    registry.add(ToolSpec::new("file.set_line_ending", Level::Edit, set), |ide: &mut Ide, args: EndingArgs| {
        let ending = LineEnding::ALL.into_iter().find(|ending| ending.name().eq_ignore_ascii_case(args.ending.trim()));
        ide.set_line_ending(ending.ok_or_else(|| ToolError::failed(format!("unknown line ending `{}`", args.ending)))?).map_err(ToolError::failed)
    });
    let menu = "Opens the list of indentations for the active file, with converting it (interactive).";
    registry.add(ToolSpec::new("file.select_indentation", Level::Edit, menu).command("Select Indentation..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_indentation_menu();
        Ok(())
    });
    let set = "Says what the Tab key and new lines put into the active file until it is closed. Its text stays; see editor.indentation_to_spaces.";
    registry.add(ToolSpec::new("file.set_indentation", Level::Edit, set), |ide: &mut Ide, args: IndentArgs| {
        let indent = indent_of(ide, &args)?;
        ide.set_indentation(indent).map_err(ToolError::failed)
    });

    for (name, title, style) in [
        ("editor.indentation_to_spaces", "Convert Indentation to Spaces", IndentStyle::Spaces),
        ("editor.indentation_to_tabs", "Convert Indentation to Tabs", IndentStyle::Tabs),
    ] {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title}: in the whole active file, not saved. Returns how many lines changed."));
        registry.add(spec.command(title), move |ide: &mut Ide, _: NoArgs| {
            ide.convert_indentation(style).map(|lines| json!({ "lines": lines })).map_err(ToolError::failed)
        });
    }
}
