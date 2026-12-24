//! Gives `aide.exe` its icon: writes the icon file as a Windows resource
//! file and hands it to the linker. Other targets need nothing here; the
//! window icon is set when the window is made.
//!
//! Also has the library that reads debug information loaded only when a
//! program is profiled, not at every start.

use std::path::Path;

const ICON: &str = "../../assets/aide.ico";
/// Resource types of a single icon image and of the list of them.
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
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

/// The contents of a `.res` file holding every image of the icon file
/// `ico` and, as resource 1, the list that names them.
fn resource_file(ico: &[u8]) -> Vec<u8> {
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
    std::fs::write(&out, resource_file(&ico)).expect("the build folder can be written");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
