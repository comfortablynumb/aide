//! Tools for what lies below the source of the paused program: data
//! breakpoints, memory, machine code and registers.

use super::debug::answer;
use crate::debug::{memory_row, DebugView, ROW_BYTES};
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

/// Rows of memory and instructions a tool returns.
const ROWS: u64 = 32;

#[derive(Deserialize, JsonSchema)]
struct PlaceArgs {
    /// An expression of the selected frame, or an address (`0x...`). Left out, the variable selected in the Debug tool window.
    expression: Option<String>,
}

pub fn register(registry: &mut Registry<Ide>) {
    let change = "Stops the program when a value is written (a data breakpoint, for this session only); asked again for the same value, it stops no more.";
    let spec = ToolSpec::new("debug.break_on_change", Level::Execute, change).command("Break When the Selected Variable Changes");
    registry.add_outcome(spec, |ide: &mut Ide, args: PlaceArgs| {
        let result = match args.expression {
            Some(expression) => ide.break_on_change_of(&expression),
            None => ide.break_on_change(),
        };
        result.map_err(ToolError::failed)?;
        Ok(answer(ide, |ide| ide.debug.data_said.take().map(|said| said.map(Value::from).map_err(ToolError::failed))))
    });
    let memory = "Shows the memory at an address or an expression in the Debug tool window; `debug.low_level` returns it shortly after.";
    registry.add(ToolSpec::new("debug.show_memory", Level::Read, memory).command("Show in Memory"), |ide: &mut Ide, args: PlaceArgs| {
        ide.request_redraw();
        let result = match args.expression {
            Some(expression) => ide.show_memory(&expression),
            None => ide.show_selected_memory(),
        };
        result.map_err(ToolError::failed)
    });
    let shown = "What the Memory and Disassembly views of the Debug tool window show: rows of memory, instructions from the first shown on, registers, \
                 and the breakpoints on data. A view is filled while it is shown (`debug.view`).";
    registry.add(ToolSpec::new("debug.low_level", Level::Read, shown), |ide: &mut Ide, _: NoArgs| Ok(low_level(ide)));
    let command = ToolSpec::new("debug.show_disassembly", Level::Read, "Shows the machine code and the registers of the selected frame.");
    registry.add(command.command("Show Disassembly"), |ide: &mut Ide, _: NoArgs| {
        ide.dock.show("debug");
        ide.show_debug_view(DebugView::Code);
        Ok(())
    });
}

fn low_level(ide: &Ide) -> Value {
    let low = &ide.debug.low;
    let rows = (!low.memory.bytes.bytes.is_empty()).then_some(low.memory.bytes.address).map(|first| {
        let row = |index: u64| memory_row(&low.memory.bytes, first.saturating_add(index * ROW_BYTES));
        (0..ROWS).map(row).collect::<Vec<_>>()
    });
    let registers: Vec<Value> =
        low.registers.iter().map(|register| json!({ "name": register.name, "value": register.value, "changed": register.changed })).collect();
    json!({
        "memory": rows,
        "memory_error": low.memory.error,
        "current_instruction": ide.current_instruction().map(|address| format!("{address:#x}")),
        "instructions": low.code.items.iter().skip(low.code.scroll).take(ROWS as usize).collect::<Vec<_>>(),
        "code_error": low.code.error,
        "registers": registers,
        "data_breakpoints": ide.debug.data,
    })
}
