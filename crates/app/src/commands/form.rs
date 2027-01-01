//! Tools for the form dialogs (Run Configurations, Open): read what is
//! shown, fill in fields, choose an entry of the list, press a button.

use crate::form::{Control, Form, FormEvent};
use crate::ide::Ide;
use aide_tools::{Level, NoArgs, Registry, ToolError, ToolSpec};
use serde_json::{json, Value};

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct SetArgs {
    /// Key of the field, as form.state lists it.
    field: String,
    /// Its new value; `true` or `false` for a switch.
    value: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct NameArgs {
    /// The label, as form.state lists it.
    label: String,
}

fn state(form: &Form) -> Value {
    let kind = |control: &Control| match control {
        Control::Text(_) => "text",
        Control::Choice { .. } => "choice",
        Control::Check(_) => "switch",
        Control::Action => "action",
        Control::Heading => "heading",
        Control::Line => "line",
    };
    let field = |field: &crate::form::Field| json!({ "key": field.key, "label": field.label, "kind": kind(&field.control), "value": form.value(&field.key), "help": field.hint, "options": field.options.iter().map(|option| option.value.as_str()).collect::<Vec<_>>() });
    let entry = |(index, item): (usize, &crate::form::SideItem)| json!({ "label": item.label, "heading": item.heading, "open": item.heading && item.open, "selected": index == form.side_selected && !item.heading });
    json!({
        "title": form.title,
        "entries": form.side.iter().enumerate().map(entry).collect::<Vec<_>>(),
        "fields": form.fields.iter().map(field).collect::<Vec<_>>(),
        "buttons": form.buttons.iter().map(|button| button.label).collect::<Vec<_>>(),
        "note": form.note,
        "error": form.error,
    })
}

fn choose(form: &mut Form, label: &str) -> Result<FormEvent, String> {
    let side = form.side.iter().position(|item| !item.heading && item.label == label).map(FormEvent::Side);
    let action = form.fields.iter().find(|field| field.control == Control::Action && field.label == label).map(|field| FormEvent::Act(field.key.clone()));
    side.or(action).ok_or_else(|| format!("the form has no entry or action called `{label}`"))
}

fn press(form: &mut Form, label: &str) -> Result<FormEvent, String> {
    let button = form.buttons.iter().find(|button| button.label == label);
    button.map(|button| FormEvent::Button(button.key)).ok_or_else(|| format!("the form has no button `{label}`"))
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("form", "The form dialogs (Run Configurations, Open): read them, fill in fields, press buttons.");
    let read = "The open form dialog: its entries (the list on the left), fields with their values, buttons, what it would do and what is wrong.";
    registry.add(ToolSpec::new("form.state", Level::Read, read), |ide: &mut Ide, _: NoArgs| {
        ide.modals.form.as_ref().map(state).ok_or_else(|| ToolError::failed("no form dialog is open"))
    });
    let set = "Fills in a field of the open form dialog.";
    registry.add(ToolSpec::new("form.set", Level::Edit, set), |ide: &mut Ide, args: SetArgs| {
        let form = ide.modals.form.as_mut().ok_or_else(|| ToolError::failed("no form dialog is open"))?;
        form.set(&args.field, &args.value).map_err(ToolError::failed)?;
        // What is wrong with the value is part of the state returned.
        let _ = ide.drive_form(|_| Ok(FormEvent::Changed));
        ide.modals.form.as_ref().map(state).ok_or_else(|| ToolError::failed("no form dialog is open"))
    });
    let entry = "Chooses an entry of the list on the left of the open form dialog, or one of its action rows, by label.";
    registry.add(ToolSpec::new("form.choose", Level::Execute, entry), |ide: &mut Ide, args: NameArgs| {
        ide.drive_form(|form| choose(form, &args.label)).map_err(ToolError::failed)
    });
    let button = "Presses a button of the open form dialog by label (e.g. Save); fails with what the dialog says is wrong.";
    registry.add(ToolSpec::new("form.press", Level::Execute, button), |ide: &mut Ide, args: NameArgs| {
        ide.drive_form(|form| press(form, &args.label)).map_err(ToolError::failed)
    });
}
