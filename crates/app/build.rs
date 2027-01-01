//! Gives `aide.exe` its icon, its name and its version: writes them as a
//! Windows resource file and hands it to the linker. Other targets need
//! nothing here; the window icon is set when the window is made.
//!
//! Also has the library that reads debug information loaded only when a
//! program is profiled, not at every start.

use std::path::Path;

const ICON: &str = "../../assets/aide.ico";
/// Resource types of a single icon image and of the list of them.
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// Resource type of what the system shows about a program.
const RT_VERSION: u16 = 16;
/// The language of the texts: US English, in UTF-16.
const LANGUAGE: [u16; 2] = [0x0409, 0x04B0];
/// Size of an image's entry in the list at the start of an icon file.
const ENTRY: usize = 16;

fn le16(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn le32(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// Appends one resource: its header (type and name given as numbers),
/// then the data, padded to four bytes.
fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());

    for number in [kind, id] {
        out.extend(0xFFFFu16.to_le_bytes());
        out.extend(number.to_le_bytes());
    }

    // Data version, memory flags (moveable, pure, discardable), language
    // (US English), version, characteristics.
    out.extend(0u32.to_le_bytes());
    out.extend(0x1030u16.to_le_bytes());
    out.extend(0x0409u16.to_le_bytes());
    out.extend([0u8; 8]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// What a block of the version resource holds itself.
enum Value<'a> {
    Nothing,
    Bytes(Vec<u8>),
    Text(&'a str),
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// A block of the version resource: its length, its name, its value and
/// the blocks inside it, each at a multiple of four bytes.
fn version_block(name: &str, value: &Value, inside: &[Vec<u8>]) -> Vec<u8> {
    // The length of a text is counted in characters.
    let (length, is_text, bytes) = match value {
        Value::Nothing => (0, 1u16, Vec::new()),
        Value::Bytes(bytes) => (bytes.len(), 0, bytes.clone()),
        Value::Text(text) => (utf16(text).len() / 2, 1, utf16(text)),
    };
    let mut out = [[0, 0], (length as u16).to_le_bytes(), is_text.to_le_bytes()].concat();
    out.extend(utf16(name));

    for part in std::iter::once(&bytes).chain(inside) {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(part);
    }

    let whole = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&whole);
    out
}

/// The name and the version of the program, as Explorer, the Task Manager
/// and notifications show them.
fn version_resource(version: &str) -> Vec<u8> {
    let mut numbers = version.split(['.', '-']).map(|part| part.parse::<u32>().unwrap_or(0)).chain([0; 4]);
    let [major, minor, patch] = [(); 3].map(|()| numbers.next().unwrap_or(0));
    let number = [major << 16 | minor, patch << 16];
    // Signature, version of this structure, version of the file and of the
    // product, no flags, for 32-bit Windows and later, an application.
    let fixed = [0xFEEF_04BD, 0x1_0000, number[0], number[1], number[0], number[1], 0x3F, 0, 0x4_0004, 1, 0, 0, 0];
    let texts = [
        ("FileDescription", "AIDE"),
        ("FileVersion", version),
        ("InternalName", "aide"),
        ("OriginalFilename", "aide.exe"),
        ("ProductName", "AIDE"),
        ("ProductVersion", version),
    ];
    let texts: Vec<Vec<u8>> = texts.iter().map(|(name, text)| version_block(name, &Value::Text(text), &[])).collect();
    let table = version_block(&format!("{:04x}{:04x}", LANGUAGE[0], LANGUAGE[1]), &Value::Nothing, &texts);
    let translation = version_block("Translation", &Value::Bytes(LANGUAGE.iter().flat_map(|code| code.to_le_bytes()).collect()), &[]);
    let inside = [version_block("StringFileInfo", &Value::Nothing, &[table]), version_block("VarFileInfo", &Value::Nothing, &[translation])];
    version_block("VS_VERSION_INFO", &Value::Bytes(fixed.iter().flat_map(|number: &u32| number.to_le_bytes()).collect()), &inside)
}

/// The contents of a `.res` file holding every image of the icon file
/// `ico` and, as resource 1, the list that names them, and the `version`.
fn resource_file(ico: &[u8], version: &str) -> Vec<u8> {
    let count = le16(ico, 4);
    let mut out = Vec::new();
    // A resource file starts with an empty resource.
    push_resource(&mut out, 0, 0, &[]);
    let mut group = ico[..6].to_vec();

    for index in 0..count {
        let entry = &ico[6 + index * ENTRY..6 + (index + 1) * ENTRY];
        let (size, offset) = (le32(entry, 8), le32(entry, 12));
        let id = index as u16 + 1;
        push_resource(&mut out, RT_ICON, id, &ico[offset..offset + size]);
        // The list entry is the file's entry with the image's resource
        // number in place of its offset in the file.
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }

    push_resource(&mut out, RT_GROUP_ICON, 1, &group);
    push_resource(&mut out, RT_VERSION, 1, &version_resource(version));
    out
}

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();

    if target("OS") != "windows" || target("ENV") != "msvc" {
        return;
    }

    println!("cargo:rustc-link-arg-bins=/DELAYLOAD:dbghelp.dll");
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    // The tests of the program do not use it.
    println!("cargo:rustc-link-arg-bins=/IGNORE:4199");
    let ico = std::fs::read(ICON).expect("the icon file assets/aide.ico is part of the repository");
    let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("aide.res");
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
    std::fs::write(&out, resource_file(&ico, &version)).expect("the build folder can be written");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
