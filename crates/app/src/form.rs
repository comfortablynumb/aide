//! A dialog made of a form: an optional list on the left, rows of text
//! fields, choices, switches and actions on the right, and buttons at
//! the bottom. The Run Configurations and the Open dialogs are forms.

use crate::fields::FieldId;
use crate::ide::Ide;
use crate::target::Target;
use crate::text_field::{FieldKey, TextField};
use aide_ui::{Key, KeyPress};

/// What a row of the form is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// A line of text to type.
    Text(TextField),
    /// One of a few values, stepped through with arrows.
    Choice { options: Vec<String>, selected: usize },
    /// On or off.
    Check(bool),
    /// A row that does something when chosen.
    Action,
    /// A title above the rows that follow.
    Heading,
    /// A line of text.
    Line,
}

impl Control {
    /// Whether there is nothing to fill in or to press.
    pub(crate) fn is_text(&self) -> bool {
        matches!(self, Control::Heading | Control::Line)
    }
}

/// A value a text field offers in the list under it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Suggestion {
    pub value: String,
    /// Shown dimmed beside the value: where it comes from.
    pub detail: String,
    /// Another field (key, value) that taking the suggestion fills in
    /// too, e.g. the folder a package is in.
    pub fills: Option<(String, String)>,
}

impl Suggestion {
    pub fn new(value: &str, detail: &str) -> Self {
        Self { value: value.into(), detail: detail.into(), fills: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub key: String,
    pub label: String,
    /// Help for the row; action rows show it beside their label.
    pub hint: String,
    pub control: Control,
    /// What a text field offers to choose from; anything may be typed.
    pub options: Vec<Suggestion>,
    /// Drawn at the top right of the form instead of as a row: a choice
    /// that is about the whole form.
    pub corner: bool,
    /// Shown dimmed in an empty text field: what leaving it empty means.
    pub placeholder: String,
    /// Lines a text field is high. With more than one, Enter starts a new
    /// line in it.
    pub rows: usize,
}

impl Field {
    pub fn text(key: &str, label: &str, hint: &str) -> Self {
        let (control, options) = (Control::Text(TextField::default()), Vec::new());
        Self { key: key.into(), label: label.into(), hint: hint.into(), control, options, corner: false, placeholder: String::new(), rows: 1 }
    }

    /// The same text field for a text of several lines.
    pub fn of_rows(mut self, rows: usize) -> Self {
        self.rows = rows;
        self
    }

    /// The same text field offering `options`.
    pub fn offering(mut self, options: Vec<Suggestion>) -> Self {
        self.options = options;
        self
    }

    /// The same text field saying, while empty, what empty means.
    pub fn placeholder(mut self, text: &str) -> Self {
        self.placeholder = text.to_string();
        self
    }

    /// The same text field holding the first value it offers.
    pub fn preset(self) -> Self {
        match self.options.first().map(|option| option.value.clone()) {
            Some(value) => self.with(&value),
            None => self,
        }
    }

    pub fn check(key: &str, label: &str, hint: &str) -> Self {
        Self { control: Control::Check(false), ..Self::text(key, label, hint) }
    }

    pub fn choice(key: &str, label: &str, options: &[&str]) -> Self {
        let options = options.iter().map(|option| option.to_string()).collect();
        Self { control: Control::Choice { options, selected: 0 }, ..Self::text(key, label, "") }
    }

    pub fn action(key: &str, label: &str, hint: &str) -> Self {
        Self { control: Control::Action, ..Self::text(key, label, hint) }
    }

    pub fn heading(label: &str) -> Self {
        Self { control: Control::Heading, ..Self::text("", label, "") }
    }

    /// What is in a text field, without the space around it.
    pub fn text_in(&self) -> &str {
        match &self.control {
            Control::Text(text) => text.trim(),
            _ => "",
        }
    }

    /// A line of text that explains something.
    pub fn line(text: &str) -> Self {
        Self { control: Control::Line, ..Self::text("", text, "") }
    }

    /// The same field, drawn at the top right of the form.
    pub fn in_corner(mut self) -> Self {
        self.corner = true;
        self
    }

    /// The same field holding `value`.
    pub fn with(mut self, value: &str) -> Self {
        match &mut self.control {
            Control::Text(text) => *text = value.into(),
            Control::Choice { options, selected } => *selected = options.iter().position(|option| option == value).unwrap_or(0),
            Control::Check(on) => *on = value == "true",
            Control::Action | Control::Heading | Control::Line => {}
        }

        self
    }
}

/// An entry of the tree on the left: a group (`heading`), or one of
/// the entries under the group before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideItem {
    pub key: String,
    pub label: String,
    pub heading: bool,
    /// Shown dimmed at the right of the entry: what it applies to.
    pub detail: String,
    /// Of a group: whether its entries are shown.
    pub open: bool,
}

impl SideItem {
    /// A group of the tree, with its entries shown or not.
    pub fn group(label: &str, detail: &str, open: bool) -> Self {
        Self { key: String::new(), label: label.into(), heading: true, detail: detail.into(), open }
    }

    pub fn entry(key: String, label: &str, detail: &str) -> Self {
        Self { key, label: label.into(), heading: false, detail: detail.into(), open: false }
    }
}

/// Fills in what the values already in `fields` bring along: a field
/// holding a suggestion that names another field's value sets that
/// field, when it is empty.
pub fn fill_linked(fields: &mut [Field]) {
    let chosen = |field: &Field| match &field.control {
        Control::Text(text) => field.options.iter().find(|option| option.value == text.as_str()).and_then(|option| option.fills.clone()),
        _ => None,
    };
    let fills: Vec<(String, String)> = fields.iter().filter_map(chosen).collect();

    for (key, value) in fills {
        if let Some(field) = fields.iter_mut().find(|field| field.key == key && field.control == Control::Text(TextField::default())) {
            field.control = Control::Text(value.into());
        }
    }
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
    /// Asks what to do with unsaved changes.
    Unsaved,
    /// Asks before replacing text in many files.
    ReplaceFiles,
    /// Asks before a file is moved to another folder.
    MovePath,
    /// Asks for the names of pasted files.
    Paste,
    /// Asks whether the programs of the folder may run.
    Trust,
    /// What a pull request says and where it goes.
    PullRequest,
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
    /// The row the error is about, marked in the form.
    pub wrong: Option<usize>,
    /// True while the suggestions of the focused field are listed, and
    /// the one the keyboard is on.
    pub listing: bool,
    pub picked: Option<usize>,
}

impl Form {
    pub fn new(kind: FormKind, title: &str) -> Self {
        let (side, fields, buttons) = (Vec::new(), Vec::new(), Vec::new());
        let (note, error) = (String::new(), String::new());
        Self { kind, title: title.into(), side, side_selected: 0, fields, focus: 0, buttons, note, error, wrong: None, listing: false, picked: None }
    }

    /// Replaces the rows and puts the keyboard on the first usable one.
    pub fn set_fields(&mut self, fields: Vec<Field>) {
        self.fields = fields;
        self.focus = self.fields.iter().position(|field| !field.control.is_text()).unwrap_or(0);
        self.close_list();
    }

    fn close_list(&mut self) {
        (self.listing, self.picked) = (false, None);
    }

    fn has_options(&self) -> bool {
        self.fields.get(self.focus).is_some_and(|field| !field.options.is_empty() && matches!(field.control, Control::Text(_)))
    }

    /// The suggestions listed under the focused field: those that
    /// contain what is typed, or all once one of them is in the field.
    pub fn offered(&self) -> Vec<&Suggestion> {
        let Some(Field { control: Control::Text(text), options, .. }) = self.fields.get(self.focus).filter(|_| self.listing) else {
            return Vec::new();
        };
        let typed = text.trim().to_lowercase();
        let exact = options.iter().any(|option| option.value.to_lowercase() == typed);
        options.iter().filter(|option| exact || option.value.to_lowercase().contains(&typed)).collect()
    }

    /// Puts the `index`-th listed suggestion in the field, and what it
    /// fills in besides.
    fn accept(&mut self, index: usize) -> FormEvent {
        let Some(chosen) = self.offered().get(index).map(|option| (*option).clone()) else {
            return FormEvent::None;
        };
        self.fields[self.focus].control = Control::Text(chosen.value.into());

        if let Some((at, value)) = chosen.fills.and_then(|(key, value)| self.fields.iter().position(|field| field.key == key).map(|at| (at, value))) {
            self.fields[at].control = Control::Text(value.into());
        }

        self.close_list();
        FormEvent::Changed
    }

    /// Keys of the list of suggestions: Down opens it and moves in it,
    /// Up leaves it at its top, Enter takes the suggestion, Escape
    /// closes it. `None` when the key is not for the list.
    fn list_key(&mut self, press: &KeyPress) -> Option<FormEvent> {
        if press.modifiers.alt || !self.has_options() {
            return None;
        }

        if !self.listing && press.key == Key::Down {
            self.listing = true;
        }

        let count = self.offered().len();

        match (press.key, self.picked) {
            _ if count == 0 => return None,
            (Key::Escape, _) => self.close_list(),
            (Key::Down, picked) => self.picked = Some(picked.map_or(0, |at| (at + 1).min(count - 1))),
            (Key::Up, Some(at)) if at > 0 => self.picked = Some(at - 1),
            (Key::Up, _) => self.close_list(),
            (Key::Enter, Some(at)) => return Some(self.accept(at)),
            _ => return None,
        }

        Some(FormEvent::None)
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

    /// The help of the row that has the keyboard.
    pub fn hint(&self) -> &str {
        self.fields.get(self.focus).map(|field| field.hint.as_str()).unwrap_or_default()
    }

    /// The line above the buttons: which keys work on the row that has
    /// the keyboard. A choice at the top right has its help there too.
    pub fn tip(&self) -> &str {
        match self.fields.get(self.focus) {
            Some(field) if field.corner => &field.hint,
            Some(Field { control: Control::Text(_), options, .. }) if !options.is_empty() => "Down lists what the project has; anything else may be typed",
            Some(Field { control: Control::Text(_), rows: 2.., .. }) => "Enter starts a new line; Ctrl+Enter presses the main button",
            Some(Field { control: Control::Choice { .. }, .. }) => "Left and Right change the value",
            Some(Field { control: Control::Check(_), .. }) => "Space or a click switches it",
            _ => "",
        }
    }

    /// Whether the `index`-th entry of the tree is shown: a group
    /// always, an entry when the group it is under is open.
    pub fn side_shown(&self, index: usize) -> bool {
        let group = self.side[..index.min(self.side.len())].iter().rfind(|item| item.heading);
        self.side.get(index).is_some_and(|item| item.heading) || group.is_none_or(|group| group.open)
    }

    /// Makes the `index`-th entry the chosen one, its group open.
    pub fn choose_side(&mut self, index: usize) {
        let before = index.min(self.side.len());

        if let Some(group) = self.side[..before].iter_mut().rfind(|item| item.heading) {
            group.open = true;
        }

        self.side_selected = index;
    }

    fn move_focus(&mut self, delta: isize) {
        let count = self.fields.len() as isize;
        let mut at = self.focus as isize;

        for _ in 0..count {
            at = (at + delta).rem_euclid(count);

            if !self.fields[at as usize].control.is_text() {
                self.focus = at as usize;
                self.close_list();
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

    /// Whether the keyboard is in a text field of several lines.
    fn is_in_tall(&self) -> bool {
        self.fields.get(self.focus).is_some_and(|field| field.rows > 1)
    }

    /// Adds typed or pasted text to the text field that has the keyboard.
    pub fn insert(&mut self, text: &str) -> FormEvent {
        let tall = self.is_in_tall();

        match self.fields.get_mut(self.focus).map(|field| &mut field.control) {
            Some(Control::Text(value)) => {
                value.insert(&text.chars().filter(|c| !c.is_control() || (tall && *c == '\n')).collect::<String>());
                self.typed()
            }
            _ => FormEvent::None,
        }
    }

    fn erase(&mut self) -> FormEvent {
        match self.fields.get_mut(self.focus).map(|field| &mut field.control) {
            Some(Control::Text(value)) => {
                value.backspace();
                self.typed()
            }
            _ => FormEvent::None,
        }
    }

    /// The text of the field was edited: that narrows the suggestions down.
    fn typed(&mut self) -> FormEvent {
        (self.listing, self.picked) = (true, None);
        FormEvent::Changed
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
        let at = self.fields.iter().position(|field| field.key == key && field.control != Control::Action && !field.control.is_text());
        let at = at.ok_or_else(|| format!("the form has no field `{key}` to fill in"))?;
        self.fields[at] = self.fields[at].clone().with(value);
        self.focus = at;
        self.close_list();
        Ok(())
    }

    /// Up, Down and Tab move between the rows (with Alt: in the list
    /// on the left; in a field that offers suggestions Down lists them),
    /// Left, Right and Space change a choice or a switch, Enter presses
    /// the main button or the action row (in a text of several lines
    /// only with Ctrl), Escape closes.
    pub fn key(&mut self, press: &KeyPress) -> FormEvent {
        if let Some(event) = self.list_key(press) {
            return event;
        }

        let back = press.modifiers.shift;
        let is_text = matches!(self.fields.get(self.focus).map(|field| &field.control), Some(Control::Text(_)));

        match press.key {
            Key::Escape => return FormEvent::Close,
            Key::Delete if self.kind == FormKind::Unsaved => return FormEvent::Button("discard"),
            Key::Up | Key::Down if press.modifiers.alt => {
                return self.side_step(if press.key == Key::Up { -1 } else { 1 }).map_or(FormEvent::None, FormEvent::Side);
            }
            Key::Up => self.move_focus(-1),
            Key::Down => self.move_focus(1),
            Key::Tab => self.move_focus(if back { -1 } else { 1 }),
            Key::Enter if self.is_in_tall() && !press.modifiers.is_command() => return self.insert("\n"),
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
        if let Some(Target::FormOption(index)) = target {
            return self.accept(*index);
        }

        self.close_list();

        match target {
            Some(Target::FormField(index)) => {
                self.focus = (*index).min(self.fields.len().saturating_sub(1));
                // A click on a field lists what it offers.
                self.listing = self.has_options();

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
            // A group opens and closes; an entry is chosen.
            Some(Target::FormSide(index)) => match self.side.get_mut(*index).filter(|item| item.heading) {
                Some(group) => {
                    group.open = !group.open;
                    FormEvent::None
                }
                None => FormEvent::Side(*index),
            },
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

    /// Keys while a form is open; nothing reaches the editor. A text
    /// field takes the ones that edit it.
    pub(crate) fn form_key(&mut self, press: &KeyPress) {
        let Some(focus) = self.modals.form.as_ref().map(|form| form.focus) else {
            return;
        };
        let done = self.type_in(FieldId::Form(focus), press);
        let Some(form) = &mut self.modals.form else {
            return;
        };
        let event = match done {
            FieldKey::Changed => form.typed(),
            FieldKey::Moved => FormEvent::None,
            FieldKey::Ignored => form.key(press),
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
            (event, Some(FormKind::Unsaved)) => self.unsaved_form_event(event),
            (event, Some(FormKind::ReplaceFiles)) => self.replace_form_event(event),
            (event, Some(FormKind::MovePath)) => self.move_form_event(event),
            (event, Some(FormKind::Paste)) => self.paste_form_event(event),
            (event, Some(FormKind::Trust)) => self.trust_form_event(event),
            (event, Some(FormKind::PullRequest)) => self.pull_form_event(event),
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
            .map(|label| SideItem { detail: String::new(), key: label.into(), label: label.into(), heading: label == "Rust", open: true })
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
    fn a_field_offers_suggestions_that_typing_narrows_and_enter_or_a_click_takes() {
        let mut form = form();
        let api = Suggestion { fills: Some(("folder".into(), "services".into())), ..Suggestion::new("api", "services/api") };
        form.set_fields(vec![
            Field::text("package", "Package", "the crate").offering(vec![api, Suggestion::new("app", ""), Suggestion::new("web", "")]),
            Field::text("folder", "Folder", ""),
        ]);
        assert!(form.offered().is_empty() && form.tip().starts_with("Down lists what the project has"));
        assert_eq!(form.key(&press(Key::Down)), FormEvent::None);
        assert_eq!((form.offered().len(), form.picked, form.focus), (3, Some(0), 0), "Down opens the list instead of leaving the field");
        form.key(&press(Key::Up));
        assert!(!form.listing, "Up at the top closes it");
        form.key(&typed("a"));
        form.key(&typed("p"));
        assert_eq!(form.offered().iter().map(|option| option.value.as_str()).collect::<Vec<_>>(), ["api", "app"]);
        assert_eq!(form.key(&press(Key::Enter)), FormEvent::Button("save"), "nothing is picked yet");
        form.key(&press(Key::Down));
        assert_eq!(form.key(&press(Key::Enter)), FormEvent::Changed);
        assert_eq!((form.value("package"), form.value("folder"), form.listing), ("api".to_string(), "services".to_string(), false));
        assert_eq!(form.click(Some(&Target::FormField(0))), FormEvent::None);
        assert_eq!(form.offered().len(), 3, "with a suggestion in the field all are listed again");
        assert_eq!(form.click(Some(&Target::FormOption(2))), FormEvent::Changed);
        assert_eq!(form.value("package"), "web");
        form.click(Some(&Target::FormField(0)));
        assert_eq!(form.key(&press(Key::Escape)), FormEvent::None, "Escape closes the list first");
        assert_eq!(form.key(&press(Key::Escape)), FormEvent::Close);
        form.click(Some(&Target::FormField(0)));
        form.key(&press(Key::Tab));
        assert_eq!((form.focus, form.listing), (1, false));
        assert_eq!(form.key(&press(Key::Down)), FormEvent::None);
        assert_eq!(form.focus, 0, "a field without suggestions lets Down move on");
    }

    #[test]
    fn in_a_text_of_several_lines_enter_starts_a_new_one() {
        let mut form = form();
        form.set_fields(vec![Field::text("body", "Description", "").of_rows(4), Field::check("draft", "Draft", "")]);
        form.insert("one\r\ntwo");
        assert_eq!(form.key(&press(Key::Enter)), FormEvent::Changed);
        form.key(&typed("3"));
        assert_eq!((form.value("body").as_str(), form.tip().starts_with("Enter starts")), ("one\ntwo\n3", true));
        let with_ctrl = KeyPress { key: Key::Enter, modifiers: Modifiers { ctrl: true, ..Modifiers::NONE }, text: None };
        assert_eq!(form.key(&with_ctrl), FormEvent::Button("save"));
        form.key(&press(Key::Tab));
        assert_eq!((form.focus, form.key(&press(Key::Enter))), (1, FormEvent::Button("save")));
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
