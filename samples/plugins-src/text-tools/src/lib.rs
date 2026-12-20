//! A sample AIDE plugin: text commands for the selection.
//!
//! Build with `cargo build --release --target wasm32-unknown-unknown` and
//! copy the `.wasm` next to `plugin.toml`.

#[link(wasm_import_module = "aide")]
extern "C" {
    fn text_len(kind: i32) -> i32;
    fn text_read(kind: i32, ptr: *mut u8);
    fn replace_selection(ptr: *const u8, len: i32);
    fn set_status(ptr: *const u8, len: i32);
}

const SELECTION: i32 = 0;

fn selection() -> String {
    let mut bytes = vec![0u8; unsafe { text_len(SELECTION) } as usize];
    unsafe { text_read(SELECTION, bytes.as_mut_ptr()) };
    String::from_utf8(bytes).unwrap_or_default()
}

fn replace(text: &str) {
    unsafe { replace_selection(text.as_ptr(), text.len() as i32) }
}

fn status(text: &str) {
    unsafe { set_status(text.as_ptr(), text.len() as i32) }
}

fn sort_lines(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    let ending = if text.ends_with('\n') { "\n" } else { "" };
    lines.join("\n") + ending
}

/// Entry point: `command` is the position of the command in `plugin.toml`.
#[no_mangle]
pub extern "C" fn aide_run(command: i32) -> i32 {
    let text = selection();

    match command {
        0 => replace(&text.to_uppercase()),
        1 => replace(&sort_lines(&text)),
        2 => status(&format!("{} words, {} characters selected", text.split_whitespace().count(), text.chars().count())),
        _ => return 1,
    }

    0
}
