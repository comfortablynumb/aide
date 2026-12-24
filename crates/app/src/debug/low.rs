//! What lies below the source of the paused program: its memory, its
//! machine code and the registers. Each is asked for only while its view
//! of the Debug tool window is shown.

use super::ui::{DebugView, TreeLine};
use crate::ide::Ide;
use crate::util::rows_in;
use aide_dap::{parse_address, Instruction, Memory, StepKind, Variable};
use std::collections::BTreeMap;

/// Bytes in a row of the memory view.
pub const ROW_BYTES: u64 = 16;
/// Bytes asked for at once: more than any window shows.
const MEMORY_BYTES: usize = 2048;
const NO_MEMORY: &str = "This debugger cannot read memory";
/// Instructions asked for: before the place wanted, and in all.
const CODE_BEFORE: usize = 60;
const CODE_COUNT: usize = 200;
/// Rows kept above the current instruction.
const CODE_MARGIN: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub name: String,
    pub value: String,
    /// The value differs from the one at the previous stop.
    pub changed: bool,
}

#[derive(Debug, Default)]
pub struct MemoryView {
    /// What the adapter calls the place: an address, or a name of its
    /// own; none until a place was asked for.
    pub place: Option<String>,
    /// How far from it the view is scrolled, and what is shown is.
    offset: i64,
    shown_offset: i64,
    pub bytes: Memory,
    /// What was there at the previous stop.
    pub before: Memory,
    pub error: Option<String>,
    /// The expression whose address is being found.
    asked: Option<String>,
}

#[derive(Debug, Default)]
pub struct CodeView {
    pub items: Vec<Instruction>,
    pub scroll: usize,
    pub error: Option<String>,
    /// The address the first row shows once the answer is here, unless
    /// the current instruction is to be shown.
    top: Option<u64>,
    loading: bool,
}

#[derive(Debug, Default)]
pub struct LowLevel {
    pub memory: MemoryView,
    pub code: CodeView,
    pub registers: Vec<Register>,
    pub registers_scroll: usize,
    /// Values at the previous stop.
    known: BTreeMap<String, String>,
    /// Groups of registers that were asked for.
    groups: Vec<i64>,
}

impl LowLevel {
    /// The program runs on: what is shown is the past now.
    pub(crate) fn clear(&mut self) {
        self.memory.before = std::mem::take(&mut self.memory.bytes);
        self.memory.asked = None;
        self.code = CodeView::default();
        self.remember_registers();
        self.groups.clear();
    }

    fn remember_registers(&mut self) {
        if !self.registers.is_empty() {
            self.known = self.registers.drain(..).map(|register| (register.name, register.value)).collect();
        }
    }

    /// Takes the answer for a group of registers; the groups inside it
    /// are returned to be asked for. None when it was not asked for here.
    fn take_registers(&mut self, reference: i64, variables: &[Variable]) -> Option<Vec<i64>> {
        let asked = self.groups.iter().position(|group| *group == reference)?;
        self.groups.remove(asked);
        let is_group = |variable: &&Variable| variable.reference > 0 && variable.name.ends_with("Registers");
        let groups: Vec<i64> = variables.iter().filter(is_group).map(|variable| variable.reference).collect();
        self.groups.extend(&groups);

        for variable in variables.iter().filter(|variable| !is_group(variable)) {
            let changed = self.known.get(variable.name.trim()).is_some_and(|before| *before != variable.value);
            self.registers.push(Register { name: variable.name.trim().to_string(), value: variable.value.clone(), changed });
        }

        Some(groups)
    }
}

/// The place a value stands for: where the adapter says it is, or the
/// first address its text has.
fn place_in(variable: &Variable) -> Option<String> {
    let mut words = variable.value.split(|letter: char| !letter.is_ascii_alphanumeric());
    variable.memory.clone().or_else(|| words.find(|word| parse_address(word).is_some() && word.starts_with("0x")).map(str::to_string))
}

/// A row of the memory view as text: address, bytes, letters.
pub fn memory_row(memory: &Memory, address: u64) -> String {
    let bytes: Vec<Option<u8>> = (0..ROW_BYTES).map(|offset| memory.byte(address.saturating_add(offset))).collect();
    let hex: Vec<String> = bytes.iter().map(|byte| byte.map_or("??".to_string(), |byte| format!("{byte:02x}"))).collect();
    format!("{address:#018x}  {}  {}", hex.join(" "), bytes.iter().map(|byte| letter_of(*byte)).collect::<String>())
}

/// How a byte is written beside the numbers.
pub fn letter_of(byte: Option<u8>) -> char {
    byte.map(char::from).filter(|letter| letter.is_ascii_graphic() || *letter == ' ').unwrap_or('.')
}

impl Ide {
    /// Asks for what the shown view needs, after a stop, another frame or
    /// another view.
    pub(crate) fn refresh_low(&mut self) {
        if self.debug.stop.is_none() {
            return;
        }

        match self.debug.ui.view {
            DebugView::Memory => self.load_memory(),
            DebugView::Code => {
                self.debug.low.code.top = None;
                self.load_code(None);
                self.load_registers();
            }
            _ => {}
        }
    }

    fn load_memory(&mut self) {
        let memory = &self.debug.low.memory;
        let Some((place, offset)) = memory.place.clone().map(|place| (place, memory.offset)) else {
            return;
        };

        self.with_session(|session| session.read_memory(&place, (offset, MEMORY_BYTES)));
    }

    /// Asks for the code around `address`, or around the instruction the
    /// selected frame is at.
    fn load_code(&mut self, address: Option<u64>) {
        let current = self.debug.current_frame().and_then(|frame| frame.instruction.clone());
        let reference = address.map(|address| format!("{address:#x}")).or(current);
        let code = &mut self.debug.low.code;

        match reference.filter(|_| self.debug.active.as_ref().is_some_and(|active| active.session.abilities().disassemble)) {
            Some(reference) => {
                code.loading = true;
                self.with_session(|session| session.disassemble(&reference, (CODE_BEFORE, CODE_COUNT)));
            }
            None => code.error = Some("This debugger shows no machine code here".to_string()),
        }
    }

    /// Asks for the registers, which adapters list as a scope.
    pub(crate) fn load_registers(&mut self) {
        let scope = self.debug.rows.iter().find(|row| row.depth == 0 && row.variable.name == "Registers").map(|row| row.variable.reference);

        if let Some(reference) = scope.filter(|_| self.debug.ui.view == DebugView::Code) {
            self.debug.low.remember_registers();
            self.debug.low.groups = vec![reference];
            self.with_session(|session| session.variables(reference));
        }
    }

    /// Whether the variables that arrived are registers asked for here.
    pub(super) fn registers_arrived(&mut self, reference: i64, variables: &[Variable]) -> bool {
        let Some(groups) = self.debug.low.take_registers(reference, variables) else {
            return false;
        };
        self.with_session(|session| groups.into_iter().for_each(|group| session.variables(group)));
        true
    }

    pub(super) fn memory_arrived(&mut self, result: Result<Memory, String>) {
        let view = &mut self.debug.low.memory;

        match result {
            Ok(memory) if !memory.bytes.is_empty() => (view.bytes, view.error, view.shown_offset) = (memory, None, view.offset),
            // Past the end of what can be read: what is shown stays.
            _ if !view.bytes.bytes.is_empty() => view.offset = view.shown_offset,
            Ok(_) => view.error = Some("There is no memory to read here".to_string()),
            Err(error) => (view.bytes, view.error) = (Memory::default(), Some(error)),
        }
    }

    pub(super) fn code_arrived(&mut self, result: Result<Vec<Instruction>, String>) {
        let current = self.current_instruction();
        let code = &mut self.debug.low.code;
        code.loading = false;

        match result {
            Ok(items) if !items.is_empty() => {
                let at = |address: Option<u64>| items.iter().position(|item| Some(item.address) == address);
                let scroll = at(code.top).or_else(|| at(current).map(|index| index.saturating_sub(CODE_MARGIN)));
                (code.scroll, code.items, code.error) = (scroll.unwrap_or(0), items, None);
            }
            // Past the end of the code: what is shown stays.
            _ if !code.items.is_empty() => {}
            Ok(_) => code.error = Some("There is no machine code here".to_string()),
            Err(error) => code.error = Some(error),
        }
    }

    /// Address of the instruction the selected frame is at.
    pub fn current_instruction(&self) -> Option<u64> {
        self.debug.current_frame()?.instruction.as_deref().and_then(parse_address)
    }

    pub(super) fn scroll_memory(&mut self, delta: isize) {
        let memory = &mut self.debug.low.memory;
        memory.offset = memory.offset.saturating_add((delta as i64).saturating_mul(ROW_BYTES as i64));
        self.load_memory();
    }

    /// Moves in the machine code; more is asked for at its ends.
    pub(super) fn scroll_code(&mut self, delta: isize) {
        let rows = rows_in(self.debug.ui.rects.code, self.metrics.line);
        let code = &mut self.debug.low.code;
        let last = code.items.len().saturating_sub(rows);
        let wanted = code.scroll as isize + delta;
        code.scroll = wanted.clamp(0, last as isize) as usize;
        let beyond = wanted < 0 || wanted > last as isize;
        let Some(top) = code.items.get(code.scroll).map(|item| item.address).filter(|_| beyond && !code.loading) else {
            return;
        };
        code.top = Some(top);
        self.load_code(Some(top));
    }

    /// Shows the memory at an address or at what an expression names.
    pub fn show_memory(&mut self, place: &str) -> Result<(), String> {
        let address = parse_address(place).is_some_and(|_| place.trim().starts_with("0x"));
        self.show_memory_at(place.trim(), address)
    }

    /// The same; `known` when the adapter needs no help to find it.
    fn show_memory_at(&mut self, place: &str, known: bool) -> Result<(), String> {
        if self.debug.stop.is_none() {
            return Err("the program is not paused in the debugger".to_string());
        }

        self.dock.show("debug");
        self.debug.ui.view = DebugView::Memory;

        if !self.debug.abilities().read_memory {
            self.debug.low.memory.error = Some(NO_MEMORY.to_string());
            return Ok(());
        }

        if known {
            self.memory_at(place.to_string());
            return Ok(());
        }

        let place = place.to_string();
        let frame = self.debug.current_frame().map(|frame| frame.id);
        self.debug.low.memory.asked = Some(place.clone());
        self.with_session(|session| session.evaluate(&place, frame, "watch"));
        Ok(())
    }

    fn memory_at(&mut self, place: String) {
        let memory = &mut self.debug.low.memory;
        (memory.place, memory.offset, memory.bytes, memory.error) = (Some(place), 0, Memory::default(), None);
        self.load_memory();
    }

    /// Shows the memory of the selected line of the tree.
    pub(crate) fn show_selected_memory(&mut self) -> Result<(), String> {
        let line: TreeLine = self.selected_tree_line().ok_or("select a variable in the Debug tool window first")?;
        let known = self.debug_row(line).variable.memory.clone();
        let expression = self.selected_expression().unwrap_or_default();

        match known {
            Some(place) => self.show_memory_at(&place, true),
            None => self.show_memory(&format!("&{expression}")),
        }
    }

    /// The value of an expression whose memory is wanted.
    pub(super) fn memory_result(&mut self, expression: &str, result: &Result<Variable, String>) {
        let memory = &mut self.debug.low.memory;

        if memory.asked.as_deref() != Some(expression) {
            return;
        }

        memory.asked = None;

        match result.as_ref().map(place_in) {
            Ok(Some(place)) => self.memory_at(place),
            Ok(None) => memory.error = Some(format!("The debugger does not tell where {expression} is; Show in Memory in the menu of a variable may")),
            Err(error) => memory.error = Some(error.clone()),
        }
    }

    /// Whether steps go over one instruction: while the machine code is
    /// shown, as far as the adapter can.
    pub(super) fn steps_instructions(&self, kind: StepKind) -> bool {
        let shown = self.debug.ui.view == DebugView::Code && self.dock.is_visible("debug");
        shown && matches!(kind, StepKind::Over | StepKind::Into) && self.debug.abilities().steps_instructions
    }

    /// Goes to the source of an instruction.
    pub(crate) fn open_instruction(&mut self, index: usize) {
        let place = self.debug.low.code.items.get(index).and_then(|item| Some((item.path.clone()?, item.line)));

        if let Some(Err(error)) = place.map(|(path, line)| self.open_location(&crate::run::Location { path, line, column: 1 })) {
            self.set_status(error.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::test_support::{event, paused, paused_with, respond, SOURCE};
    use serde_json::{json, Value};

    fn able() -> Ide {
        paused_with(json!({ "supportsReadMemoryRequest": true, "supportsDisassembleRequest": true, "supportsSteppingGranularity": true }))
    }

    #[test]
    fn memory_is_read_where_an_expression_points() {
        let mut ide = able();
        ide.show_memory("&total").unwrap();
        respond(&mut ide, 9, json!({ "result": "0x20 {4}", "type": "int *" }));
        assert_eq!(ide.debug.low.memory.place.as_deref(), Some("0x20"));
        respond(&mut ide, 10, json!({ "address": "0x20", "data": "SGkA" }));
        let row = memory_row(&ide.debug.low.memory.bytes, 0x20);
        assert!(row.starts_with("0x0000000000000020  48 69 00 ??") && row.ends_with("Hi.............."), "{row}");
        ide.scroll_debug(crate::debug::DebugPane::Memory, 2);
        respond(&mut ide, 11, json!({ "address": "0x40", "data": "AQ==" }));
        assert_eq!(ide.debug.low.memory.bytes.address, 0x40);
        ide.scroll_debug(crate::debug::DebugPane::Memory, 9);
        respond(&mut ide, 12, json!({ "data": "" }));
        assert_eq!((ide.debug.low.memory.bytes.address, ide.debug.low.memory.offset), (0x40, 0x20), "there is no more");
        ide.show_memory("total").unwrap();
        respond(&mut ide, 13, json!({ "result": "4" }));
        assert!(ide.debug.low.memory.error.as_deref().is_some_and(|error| error.contains("does not tell where total is")));
    }

    #[test]
    fn a_debugger_without_memory_says_so() {
        let mut ide = paused();
        ide.show_memory("0x10").unwrap();
        assert_eq!(ide.debug.low.memory.error.as_deref(), Some(NO_MEMORY));
    }

    #[test]
    fn the_code_starts_near_the_current_instruction_and_registers_tell_what_changed() {
        let mut ide = able();
        ide.debug.frames[0].instruction = Some("0x20".into());
        ide.show_debug_view(DebugView::Code);
        let items: Vec<Value> = (0..40)
            .map(|index| json!({ "address": format!("{:#x}", 0x10 + index), "instruction": "nop", "line": 2, "location": { "path": SOURCE } }))
            .collect();
        respond(&mut ide, 9, json!({ "instructions": items }));
        assert_eq!((ide.debug.low.code.items.len(), ide.debug.low.code.scroll), (40, 12));
        respond(&mut ide, 10, json!({ "variables": [{ "name": "General Purpose Registers", "variablesReference": 102 }] }));
        respond(&mut ide, 11, json!({ "variables": [{ "name": "rax", "value": "0x1" }, { "name": "rbx", "value": "0x2" }] }));
        assert_eq!(ide.debug.low.registers.len(), 2);
        ide.debug_step(StepKind::Over).unwrap();
        respond(&mut ide, 12, Value::Null);
        assert!(ide.debug.low.registers.is_empty());
        event(&mut ide, "stopped", json!({ "reason": "step", "threadId": 7 }));
        respond(
            &mut ide,
            14,
            json!({ "stackFrames": [{ "id": 70, "name": "main", "source": { "path": SOURCE }, "line": 2, "instructionPointerReference": "0x21" }] }),
        );
        respond(&mut ide, 15, json!({ "scopes": [{ "name": "Registers", "variablesReference": 101, "expensive": true }] }));
        respond(&mut ide, 17, json!({ "variables": [{ "name": "rax", "value": "0x9" }, { "name": "rbx", "value": "0x2" }] }));
        let changed: Vec<bool> = ide.debug.low.registers.iter().map(|register| register.changed).collect();
        assert_eq!(changed, [true, false]);
    }
}
