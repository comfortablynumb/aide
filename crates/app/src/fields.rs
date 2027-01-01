//! The text fields of the window: which there are, and what keys and
//! the mouse do in them.

use crate::form::Control;
use crate::ide::Ide;
use crate::paint::{message_rows, scroll_of};
use crate::target::Target;
use crate::text_field::{offset_at, FieldKey, TextField};
use aide_ui::{Font, KeyPress, Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldId {
    /// The text of the popup or prompt.
    Query,
    /// What Replace puts in place of the text found.
    Replacement,
    /// The file mask of Find in Files.
    Mask,
    /// The expression to evaluate in the Debug tool window.
    Expression,
    CommitMessage,
    /// The message for the agent.
    AgentMessage,
    /// The command line of the Terminal tool window.
    Command,
    /// A row of the open form dialog.
    Form(usize),
    /// The filter of the shortcut list.
    Shortcuts,
}

impl FieldId {
    /// What a click on the field is besides placing the caret.
    fn under(self) -> Target {
        match self {
            FieldId::Query => Target::SearchField { mask: false },
            FieldId::Replacement => Target::SearchReplacement,
            FieldId::Mask => Target::SearchField { mask: true },
            FieldId::Expression => Target::DebugInput,
            FieldId::CommitMessage => Target::GitMessage,
            FieldId::AgentMessage => Target::AgentInput,
            FieldId::Command => Target::PanelArea("terminal".into()),
            FieldId::Form(index) => Target::FormField(index),
            FieldId::Shortcuts => Target::ShortcutFilter,
        }
    }
}

/// A press on a field: which one, where its text is, and how it was
/// scrolled when it was pressed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FieldPress {
    pub id: FieldId,
    area: Rect,
    scroll: f32,
}

impl Ide {
    /// Fields drawn in the code font, wrapped over several rows.
    fn is_message(&self, id: FieldId) -> bool {
        let is_tall = |index: usize| self.modals.form.as_ref().and_then(|form| form.fields.get(index)).is_some_and(|field| field.rows > 1);
        matches!(id, FieldId::AgentMessage | FieldId::Command | FieldId::CommitMessage) || matches!(id, FieldId::Form(index) if is_tall(index))
    }

    fn field(&self, id: FieldId) -> Option<&TextField> {
        match id {
            FieldId::Query => self.popup.as_ref().map(|popup| &popup.query),
            FieldId::Replacement => Some(&self.search.replacement),
            FieldId::Mask => Some(&self.search.mask),
            FieldId::Expression => Some(&self.debug.ui.input),
            FieldId::CommitMessage => Some(&self.vcs.ui.message),
            FieldId::AgentMessage => Some(&self.agent.input),
            FieldId::Command => Some(&self.terminal.input),
            FieldId::Shortcuts => self.prefs.as_ref().map(|prefs| &prefs.shortcuts.filter),
            FieldId::Form(index) => match &self.modals.form.as_ref()?.fields.get(index)?.control {
                Control::Text(text) => Some(text),
                _ => None,
            },
        }
    }

    fn field_mut(&mut self, id: FieldId) -> Option<&mut TextField> {
        match id {
            FieldId::Query => self.popup.as_mut().map(|popup| &mut popup.query),
            FieldId::Replacement => Some(&mut self.search.replacement),
            FieldId::Mask => Some(&mut self.search.mask),
            FieldId::Expression => Some(&mut self.debug.ui.input),
            FieldId::CommitMessage => Some(&mut self.vcs.ui.message),
            FieldId::AgentMessage => Some(&mut self.agent.input),
            FieldId::Command => Some(&mut self.terminal.input),
            FieldId::Shortcuts => self.prefs.as_mut().map(|prefs| &mut prefs.shortcuts.filter),
            FieldId::Form(index) => match &mut self.modals.form.as_mut()?.fields.get_mut(index)?.control {
                Control::Text(text) => Some(text),
                _ => None,
            },
        }
    }

    /// Gives a key to a field: typing, moving, selecting, copying and
    /// pasting in it.
    pub(crate) fn type_in(&mut self, id: FieldId, press: &KeyPress) -> FieldKey {
        let is_tall = self.is_message(id);
        // Out of its place while the clipboard, a neighbour, is used.
        let Some(mut field) = self.field_mut(id).map(std::mem::take) else {
            return FieldKey::Ignored;
        };
        let clipboard = self.services.clipboard.as_mut();
        let done = match id {
            FieldId::AgentMessage | FieldId::CommitMessage => field.key(press, clipboard),
            FieldId::Form(_) if is_tall => field.key(press, clipboard),
            // Paths and commands: a break inside them is no separator.
            FieldId::Form(_) => field.line_key(press, clipboard, ""),
            _ => field.line_key(press, clipboard, " "),
        };

        if let Some(place) = self.field_mut(id) {
            *place = field;
        }

        done
    }

    /// What is under a position, a field standing for what it is in.
    pub(crate) fn target_at(&self, position: Point) -> Option<Target> {
        self.scene.hit_test(position).map(|hit| match &hit.target {
            Target::TextField(id) => id.under(),
            target => target.clone(),
        })
    }

    /// The field under a position and how it is scrolled now.
    pub(crate) fn field_at(&self, position: Point) -> Option<FieldPress> {
        let hit = self.scene.hit_test(position)?;
        let Target::TextField(id) = hit.target else {
            return None;
        };
        let field = self.field(id)?;
        let caret = self.text_width(&field[..field.caret()]);
        // Only a field with the keyboard follows its caret.
        let scroll = if self.is_typing_in(id) { scroll_of(caret, hit.rect.w) } else { 0.0 };
        Some(FieldPress { id, area: hit.rect, scroll })
    }

    /// Whether keys go to the field.
    fn is_typing_in(&self, id: FieldId) -> bool {
        match id {
            FieldId::Query => !self.search.editing_mask && !self.search.editing_replacement,
            FieldId::Replacement => self.search.editing_replacement,
            FieldId::Mask => self.search.editing_mask,
            FieldId::Expression => self.debug.ui.typing,
            FieldId::CommitMessage => self.vcs.ui.typing,
            FieldId::Form(index) => self.modals.form.as_ref().is_some_and(|form| form.focus == index),
            FieldId::AgentMessage | FieldId::Command | FieldId::Shortcuts => true,
        }
    }

    fn text_width(&self, text: &str) -> f32 {
        self.measurer.text_width(text, Font::Ui, self.metrics.ui_size)
    }

    /// The offset in the text of a field under the mouse.
    fn field_offset(&self, press: FieldPress, position: Point) -> usize {
        let Some(field) = self.field(press.id) else {
            return 0;
        };
        let (x, y) = (position.x - press.area.x, position.y - press.area.y);

        if !self.is_message(press.id) {
            return offset_at(field, x + press.scroll, |text| self.text_width(text));
        }

        let (line, cell) = (self.metrics.line, self.metrics.cell);
        let (rows, first) = message_rows(field, (press.area.w / cell) as usize, (press.area.h / line) as usize);
        let row = rows[(first + (y / line).max(0.0) as usize).min(rows.len() - 1)].clone();
        row.start + offset_at(&field[row], x, |text| text.chars().count() as f32 * cell)
    }

    /// The mouse was pressed in a field: the caret goes there, two clicks
    /// take the word and three all of it. Dragging selects.
    pub(crate) fn click_field(&mut self, press: FieldPress, (position, clicks, extend): (Point, u8, bool)) {
        let offset = self.field_offset(press, position);
        self.input.field = Some(press);

        if let Some(field) = self.field_mut(press.id) {
            match clicks {
                2 => field.select_word(offset),
                3 => field.select_all(),
                _ => field.place(offset, extend),
            }
        }
    }

    /// Selects up to the mouse while the button is held in a field.
    pub(crate) fn drag_field(&mut self, position: Point) -> bool {
        let Some(press) = self.input.field else {
            return false;
        };
        let offset = self.field_offset(press, position);

        if let Some(field) = self.field_mut(press.id) {
            field.place(offset, true);
        }

        self.request_redraw();
        true
    }
}
