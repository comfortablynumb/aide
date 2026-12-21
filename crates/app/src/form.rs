//! A dialog made of a form: an optional list on the left, rows of text
//! fields, choices, switches and actions on the right, and buttons at
//! the bottom. The Run Configurations and the Open dialogs are forms.

use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Key, KeyPress};

/// What a row of the form is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// A line of text to type.
    Text(String),
    /// One of a few values, stepped through with arrows.
    Choice { options: Vec<String>, selected: usize },
    /// On or off.
    Check(bool),
    /// A row that does something when chosen.
    Action,
    /// A title above the rows that follow.
    Heading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub key: String,
    pub label: String,
    /// Help for the row; action rows show it beside their label.
    pub hint: String,
    pub control: Control,
}

impl Field {
    pub fn text(key: &str, label: &str, hint: &str) -> Self {
        Self { key: key.into(), label: label.into(), hint: hint.into(), control: Control::Text(String::new()) }
    }

    pub fn check(key: &str, label: &str, hint: &str) -> Self {
        Self { control: Control::Check(false), ..Self::text(key, label, hint) }
    }

    pub fn choice(key: &str, label: &str, options: &[&str]) -> Self {
        let options = options.iter().map(|option| option.to_string()).collect();
        Self { control: Control::Choice { options, selected: 0 }, ..Self::text(key, label, "Left and Right change the value") }
    }

    pub fn action(key: &str, label: &str, hint: &str) -> Self {
        Self { control: Control::Action, ..Self::text(key, label, hint) }
    }

    pub fn heading(label: &str) -> Self {
        Self { control: Control::Heading, ..Self::text("", label, "") }
    }

    /// The same field holding `value`.
    pub fn with(mut self, value: &str) -> Self {
        match &mut self.control {
            Control::Text(text) => *text = value.to_string(),
            Control::Choice { options, selected } => *selected = options.iter().position(|option| option == value).unwrap_or(0),
            Control::Check(on) => *on = value == "true",
            Control::Action | Control::Heading => {}
        }

        self
    }
}

/// An entry of the list on the left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideItem {
    pub key: String,
    pub label: String,
    pub heading: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormButton {
    pub key: &'static str,
    pub label: &'static str,
    /// The button Enter presses.
    pub primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormKind {
    RunConfigs,
    Open,
}

/// What the person did with the form, for the dialog that owns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormEvent {
    None,
    Close,
    /// A value changed.
    Changed,
    /// An entry of the list was chosen.
    Side(usize),
    /// An action row was chosen.
    Act(String),
    Button(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub kind: FormKind,
    pub title: String,
    pub side: Vec<SideItem>,
    pub side_selected: usize,
    pub fields: Vec<Field>,
    /// The row that has the keyboard.
    pub focus: usize,
    pub buttons: Vec<FormButton>,
    /// A line about what the form will do, e.g. the command it makes.
    pub note: String,
    /// What is wrong with what was entered.
    pub error: String,
}

impl Form {
    pub fn new(kind: FormKind, title: &str) -> Self {
        let (side, fields, buttons) = (Vec::new(), Vec::new(), Vec::new());
        Self { kind, title: title.into(), side, side_selected: 0, fields, focus: 0, buttons, note: String::new(), error: String::new() }
    }

    /// Replaces the rows and puts the keyboard on the first usable one.
    pub fn set_fields(&mut self, fields: Vec<Field>) {
        self.fields = fields;
        self.focus = self.fields.iter().position(|field| field.control != Control::Heading).unwrap_or(0);
    }

    fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.key == key)
    }

    /// The text of a field, trimmed; a choice gives its value, a switch
    /// `true` or nothing.
    pub fn value(&self, key: &str) -> String {
        match self.field(key).map(|field| &field.control) {
            Some(Control::Text(text)) => text.trim().to_string(),
            Some(Control::Choice { options, selected }) => options.get(*selected).cloned().unwrap_or_default(),
            Some(Control::Check(true)) => "true".to_string(),
            _ => String::new(),
        }
    }

    pub fn is_on(&self, key: &str) -> bool {
        self.value(key) == "true"
    }

    /// The help line: of the row that has the keyboard.
    pub fn hint(&self) -> &str {
        self.fields.get(self.focus).map(|field| field.hint.as_str()).unwrap_or_default()
    }

    fn move_focus(&mut self, delta: isize) {
        let count = self.fields.len() as isize;
        let mut at = self.focus as isize;

        for _ in 0..count {
            at = (at + delta).rem_euclid(count);

            if self.fields[at as usize].control != Control::Heading {
                self.focus = at as usize;
                return;
            }
        }
    }

    /// The entry of the list `delta` places away, headings skipped.
    fn side_step(&self, delta: isize) -> Option<usize> {
        let mut at = self.side_selected as isize + delta;

        while let Some(item) = usize::try_from(at).ok().and_then(|at| self.side.get(at)) {
            if !item.heading {
                return Some(at as usize);
            }

            at += delta;
        }

        None
    }

    /// Changes the value of a choice or a switch.
    fn step(&mut self, index: usize, forward: bool) -> FormEvent {
        match self.fields.get_mut(index).map(|field| &mut field.control) {
            Some(Control::Choice { options, selected }) => {
                let count = options.len().max(1) as isize;
                *selected = (*selected as isize + if forward { 1 } else { -1 }).rem_euclid(count) as usize;
                FormEvent::Changed
            }
            Some(Control::Check(on)) => {
                *on = !*on;
                FormEvent::Changed
            }
            _ => FormEvent::None,
        }
    }

    /// Adds typed or pasted text to the text field that has the keyboard.
    pub fn insert(&mut self, text: &str) -> FormEvent {
        match self.fields.get_mut(self.focus).map(|field| &mut field.control) {
            Some(Control::Text(value)) => {
                value.extend(text.chars().filter(|c| !c.is_control()));
                FormEvent::Changed
            }
            _ => FormEvent::None,
        }
    }

    fn erase(&mut self) -> FormEvent {
        match self.fields.get_mut(self.focus).map(|field| &mut field.control) {
            Some(Control::Text(value)) => {
                value.pop();
                FormEvent::Changed
            }
            _ => FormEvent::None,
        }
    }

    /// Enter: the action of the row, else the main button.
    fn confirm(&self) -> FormEvent {
        match self.fields.get(self.focus) {
            Some(Field { control: Control::Action, key, .. }) => FormEvent::Act(key.clone()),
            _ => self.buttons.iter().find(|button| button.primary).map_or(FormEvent::None, |button| FormEvent::Button(button.key)),
        }
    }

    /// Gives the field `key` a value, as typing or clicking would.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let at = self.fields.iter().position(|field| field.key == key && !matches!(field.control, Control::Action | Control::Heading));
        let at = at.ok_or_else(|| format!("the form has no field `{key}` to fill in"))?;
        self.fields[at] = self.fields[at].clone().with(value);
        self.focus = at;
        Ok(())
    }

    /// Up, Down and Tab move between the rows (with Alt: in the list),
    /// Left, Right and Space change a choice or a switch, Enter presses
    /// the main button or the action row, Escape closes.
    pub fn key(&mut self, press: &KeyPress) -> FormEvent {
        let back = press.modifiers.shift;
        let is_text = matches!(self.fields.get(self.focus).map(|field| &field.control), Some(Control::Text(_)));

        match press.key {
            Key::Escape => return FormEvent::Close,
            Key::Up | Key::Down if press.modifiers.alt => {
                return self.side_step(if press.key == Key::Up { -1 } else { 1 }).map_or(FormEvent::None, FormEvent::Side);
            }
            Key::Up => self.move_focus(-1),
            Key::Down => self.move_focus(1),
            Key::Tab => self.move_focus(if back { -1 } else { 1 }),
            Key::Enter => return self.confirm(),
            Key::Backspace => return self.erase(),
            Key::Left | Key::Right if !is_text => return self.step(self.focus, press.key == Key::Right),
            Key::Space if !is_text => return self.step(self.focus, true),
            _ => {
                if let (Some(text), false) = (&press.text, press.modifiers.ctrl) {
                    return self.insert(text);
                }
            }
        }

        FormEvent::None
    }

    /// A mouse press on a part of the form; anywhere outside closes it.
    pub fn click(&mut self, target: Option<&Target>) -> FormEvent {
        match target {
            Some(Target::FormField(index)) => {
                self.focus = (*index).min(self.fields.len().saturating_sub(1));

                match self.fields.get(*index).map(|field| (&field.control, field.key.clone())) {
                    Some((Control::Action, key)) => FormEvent::Act(key),
                    Some((Control::Check(_), _)) => self.step(*index, true),
                    _ => FormEvent::None,
                }
            }
            Some(Target::FormStep { field, forward }) => {
                self.focus = *field;
                self.step(*field, *forward)
            }
            Some(Target::FormSide(index)) => FormEvent::Side(*index),
            Some(Target::FormButton(index)) => self.buttons.get(*index).map_or(FormEvent::None, |button| FormEvent::Button(button.key)),
            Some(Target::FormArea | Target::ModalTitle(_)) => FormEvent::None,
            _ => FormEvent::Close,
        }
    }
}

impl Ide {
    /// Shows a form dialog in place of whatever else was open.
    pub(crate) fn show_form(&mut self, form: Form) {
        self.close_popup();
        self.menu = None;
        self.prefs = None;
        self.modals.form = Some(form);
        self.request_redraw();
    }

    /// Keys while a form is open; nothing reaches the editor. Ctrl+V
    /// pastes into the text field.
    pub(crate) fn form_key(&mut self, press: &KeyPress) {
        let pasted = (press.modifiers.ctrl && press.key == Key::Char('v')).then(|| self.services.clipboard.get());
        let Some(form) = &mut self.modals.form else {
            return;
        };
        let event = match pasted {
            Some(text) => form.insert(&text.unwrap_or_default()),
            None => form.key(press),
        };
        self.form_event(event);
    }

    pub(crate) fn click_form(&mut self, target: Option<Target>) {
        let Some(form) = &mut self.modals.form else {
            return;
        };
        let event = form.click(target.as_ref());
        self.form_event(event);
    }

    /// What a tool does to the open form: `act` makes the event of it.
    pub(crate) fn drive_form(&mut self, act: impl FnOnce(&mut Form) -> Result<FormEvent, String>) -> Result<(), String> {
        let form = self.modals.form.as_mut().ok_or("no form dialog is open")?;
        let event = act(form)?;
        self.form_event(event);
        // What the dialog refused is the tool's error too.
        let error = self.modals.form.as_ref().map(|form| form.error.clone()).filter(|error| !error.is_empty());
        error.map_or(Ok(()), Err)
    }

    fn form_event(&mut self, event: FormEvent) {
        let kind = self.modals.form.as_ref().map(|form| form.kind);

        match (event, kind) {
            (FormEvent::Close, _) | (_, None) => self.modals.form = None,
            (FormEvent::None, _) => {}
            (event, Some(FormKind::RunConfigs)) => self.run_form_event(event),
            (event, Some(FormKind::Open)) => self.open_form_event(event),
        }

        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_ui::Modifiers;

    fn press(key: Key) -> KeyPress {
        KeyPress { key, modifiers: Modifiers::NONE, text: None }
    }

    fn typed(text: &str) -> KeyPress {
        KeyPress { key: Key::Char(text.chars().next().unwrap_or(' ')), modifiers: Modifiers::NONE, text: Some(text.into()) }
    }

    fn form() -> Form {
        let mut form = Form::new(FormKind::Open, "Test");
        form.set_fields(vec![
            Field::heading("Group"),
            Field::text("name", "Name", "the name"),
            Field::choice("kind", "Kind", &["run", "build", "test"]),
            Field::check("release", "Release", "optimised"),
            Field::action("go", "Go", "does it"),
        ]);
        form.buttons = vec![FormButton { key: "cancel", label: "Cancel", primary: false }, FormButton { key: "save", label: "Save", primary: true }];
        form.side = ["Rust", "Cargo run", "Cargo test"]
            .into_iter()
            .map(|label| SideItem { key: label.into(), label: label.into(), heading: label == "Rust" })
            .collect();
        form.side_selected = 1;
        form
    }

    #[test]
    fn typing_goes_to_the_text_field_and_the_arrows_change_choices_and_switches() {
        let mut form = form();
        assert_eq!((form.focus, form.hint()), (1, "the name"), "the heading is skipped");
        assert_eq!(form.key(&typed("a")), FormEvent::Changed);
        form.key(&typed(" b "));
        form.key(&press(Key::Backspace));
        assert_eq!(form.value("name"), "a b");
        assert_eq!(form.key(&press(Key::Left)), FormEvent::None, "arrows do nothing in a text field");
        form.key(&press(Key::Down));
        assert_eq!(form.key(&press(Key::Right)), FormEvent::Changed);
        form.key(&press(Key::Left));
        form.key(&press(Key::Left));
        assert_eq!(form.value("kind"), "test", "the values wrap around");
        form.key(&press(Key::Tab));
        form.key(&press(Key::Space));
        assert!(form.is_on("release"));
        form.key(&press(Key::Down));
        form.key(&press(Key::Down));
        assert_eq!(form.focus, 1, "past the last row the first one follows");
        assert_eq!(form.insert("x\ny"), FormEvent::Changed);
        assert_eq!(form.value("name"), "a bxy", "pasted line breaks are left out");
    }

    #[test]
    fn a_field_is_set_by_its_key() {
        let mut form = form();
        form.set("kind", "test").unwrap();
        form.set("release", "true").unwrap();
        form.set("name", "x y").unwrap();
        assert_eq!((form.value("kind"), form.is_on("release"), form.value("name"), form.focus), ("test".into(), true, "x y".into(), 1));
        assert!(form.set("go", "x").is_err() && form.set("nope", "x").is_err());
    }

    #[test]
    fn enter_presses_the_main_button_or_the_action_row() {
        let mut form = form();
        assert_eq!(form.key(&press(Key::Enter)), FormEvent::Button("save"));
        form.focus = 4;
        assert_eq!(form.key(&press(Key::Enter)), FormEvent::Act("go".into()));
        assert_eq!(form.key(&press(Key::Escape)), FormEvent::Close);
        let alt = |key| KeyPress { key, modifiers: Modifiers { alt: true, ..Modifiers::NONE }, text: None };
        assert_eq!(form.key(&alt(Key::Down)), FormEvent::Side(2));
        assert_eq!(form.key(&alt(Key::Up)), FormEvent::None, "above the first entry is only a heading");
    }

    #[test]
    fn clicks_focus_rows_toggle_switches_and_press_buttons() {
        let mut form = form();
        assert_eq!(form.click(Some(&Target::FormField(3))), FormEvent::Changed);
        assert!(form.is_on("release") && form.focus == 3);
        assert_eq!(form.click(Some(&Target::FormStep { field: 2, forward: true })), FormEvent::Changed);
        assert_eq!(form.value("kind"), "build");
        assert_eq!(form.click(Some(&Target::FormField(4))), FormEvent::Act("go".into()));
        assert_eq!(form.click(Some(&Target::FormSide(2))), FormEvent::Side(2));
        assert_eq!(form.click(Some(&Target::FormButton(0))), FormEvent::Button("cancel"));
        assert_eq!(form.click(Some(&Target::FormArea)), FormEvent::None);
        assert_eq!(form.click(Some(&Target::FormBackdrop)), FormEvent::Close);
        assert_eq!(Field::choice("k", "K", &["a", "b"]).with("b").control, Control::Choice { options: vec!["a".into(), "b".into()], selected: 1 });
    }
}
