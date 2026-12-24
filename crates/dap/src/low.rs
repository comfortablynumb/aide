//! What lies below the source: memory, machine code, and breakpoints on
//! data instead of lines.

use crate::types::{int, list, source_path, text};
use serde::Serialize;
use serde_json::{json, Value};

/// What the adapter can do besides the basics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Abilities {
    pub data_breakpoints: bool,
    pub read_memory: bool,
    pub disassemble: bool,
    /// Steps can go over one machine instruction instead of a line.
    pub steps_instructions: bool,
}

impl Abilities {
    pub(crate) fn read(body: &Value) -> Self {
        let has = |key: &str| body.get(key).and_then(Value::as_bool) == Some(true);
        Self {
            data_breakpoints: has("supportsDataBreakpoints"),
            read_memory: has("supportsReadMemoryRequest"),
            disassemble: has("supportsDisassembleRequest"),
            steps_instructions: has("supportsSteppingGranularity"),
        }
    }
}

/// Stops the program when a value is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DataBreakpoint {
    /// The adapter's name for the data.
    pub id: String,
    /// The expression it was set for.
    pub label: String,
}

impl DataBreakpoint {
    pub(crate) fn to_json(&self) -> Value {
        json!({ "dataId": self.id, "accessType": "write" })
    }
}

/// A piece of the program's memory.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Memory {
    pub address: u64,
    pub bytes: Vec<u8>,
}

impl Memory {
    pub fn byte(&self, address: u64) -> Option<u8> {
        self.bytes.get(usize::try_from(address.checked_sub(self.address)?).ok()?).copied()
    }
}

/// One machine instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Instruction {
    pub address: u64,
    /// Its bytes as the adapter writes them, when it tells.
    pub bytes: String,
    pub text: String,
    /// The function that starts here, when the adapter tells.
    pub symbol: String,
    pub path: Option<String>,
    /// 1-based source line; 0 without one.
    pub line: usize,
}

/// Reads an address: hexadecimal with `0x`, or decimal.
pub fn parse_address(text: &str) -> Option<u64> {
    let text = text.trim();

    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => u64::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

fn address_of(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_str).and_then(parse_address)
}

/// Decodes base64; what is not part of it is passed over.
fn decode_base64(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);

    for letter in text.bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;

        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }

    bytes
}

pub(crate) fn memory(body: &Value, asked: u64) -> Memory {
    let address = address_of(body, "address").unwrap_or(asked);
    Memory { address, bytes: decode_base64(&text(body, "data")) }
}

/// The instructions; those that stand for unreadable places are left
/// out. Adapters name the source file and line only where they change.
pub(crate) fn instructions(body: &Value) -> Vec<Instruction> {
    let (mut path, mut line) = (None, 0);
    let mut found = Vec::new();

    for item in list(body, "instructions") {
        path = source_path(item.get("location")).or(path);
        line = item.get("line").map_or(line, |_| int(item, "line").max(0) as usize);
        let valid = item.get("presentationHint").and_then(Value::as_str) != Some("invalid");
        let Some(address) = address_of(item, "address").filter(|_| valid) else {
            continue;
        };
        found.push(Instruction {
            address,
            bytes: text(item, "instructionBytes"),
            text: text(item, "instruction").trim().to_string(),
            symbol: text(item, "symbol"),
            path: path.clone().filter(|_| line > 0),
            line,
        });
    }

    found
}

/// The id for a data breakpoint, or why there can be none.
pub(crate) fn data_id(body: &Value) -> Result<String, String> {
    match body.get("dataId").and_then(Value::as_str) {
        Some(id) => Ok(id.to_string()),
        None => Err(text(body, "description")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_memory_are_read() {
        assert_eq!((parse_address(" 0x7fF0"), parse_address("16"), parse_address("total")), (Some(0x7ff0), Some(16), None));
        let memory = memory(&json!({ "address": "0x10", "data": "AQL/" }), 0);
        assert_eq!(memory, Memory { address: 16, bytes: vec![1, 2, 255] });
        assert_eq!((memory.byte(18), memory.byte(19), memory.byte(15)), (Some(255), None, None));
        assert_eq!((decode_base64("SGk="), decode_base64("SA==")), (b"Hi".to_vec(), b"H".to_vec()));
    }

    #[test]
    fn instructions_keep_the_file_named_before_them() {
        let body = json!({ "instructions": [
            { "address": "0x0", "instruction": "??", "presentationHint": "invalid" },
            { "address": "0x20", "instruction": "push rbp", "instructionBytes": "55", "symbol": "main", "location": { "path": "C:\\w\\a.c" }, "line": 3 },
            { "address": "0x21", "instruction": "ret", "line": 4 },
            { "address": "0x22", "instruction": "int3" },
            { "address": "0x23", "instruction": "nop", "line": 0 }
        ] });
        let found = instructions(&body);
        assert_eq!(found.iter().map(|item| (item.address, item.line)).collect::<Vec<_>>(), [(0x20, 3), (0x21, 4), (0x22, 4), (0x23, 0)]);
        assert_eq!((found[1].path.as_deref(), found[3].path.as_deref()), (Some("C:/w/a.c"), None));
    }
}
