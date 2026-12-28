//! The reports of programs that check themselves for memory errors: the
//! address, leak, thread and memory sanitizers.

use crate::problems::split_location;

/// Parts of paths that belong to the compiler and its libraries.
const FOREIGN: [&str; 10] =
    ["vctools", "compiler-rt", "libsanitizer", "/usr/include", "/usr/lib", "sysdeps", "libstdc++", "libc++", "Microsoft Visual Studio", "ucrt"];

/// What a report is about: `heap-buffer-overflow`.
pub(crate) fn report_title(line: &str) -> Option<String> {
    if let Some((_, leaked)) = line.split_once(" leak of ") {
        let size = leaked.split_once(" in ")?.0;
        return Some(format!("memory leak of {size}"));
    }

    let (before, title) = line.split_once("Sanitizer: ")?;

    if !(before.contains("ERROR: ") || before.contains("WARNING: ")) || title.starts_with("detected memory leaks") {
        return None;
    }

    let end = [" on ", " (pid", " (0x"].iter().filter_map(|mark| title.find(mark)).min().unwrap_or(title.len());
    Some(title[..end].trim_end_matches(':').to_string())
}

/// The place in the source of a line of a stack:
/// `#0 0x55d in main /w/a.c:5:3`.
fn frame_location(line: &str) -> Option<(String, usize, usize)> {
    let frame = line.trim_start().strip_prefix('#').filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))?;
    // Some name the module last: `(app+0x4f1)`.
    let frame = frame.trim_end();
    let frame = frame.strip_suffix(')').and_then(|inner| inner.rsplit_once(" (")).filter(|(_, module)| module.contains("+0x")).map_or(frame, |(rest, _)| rest);
    let starts_path = |at: usize| {
        let rest = &frame[at + 1..];
        rest.starts_with('/') || (rest.starts_with(|c: char| c.is_ascii_alphabetic()) && (rest[1..].starts_with(":\\") || rest[1..].starts_with(":/")))
    };
    let at = frame.match_indices(' ').map(|(at, _)| at).find(|at| starts_path(*at))?;
    split_location(&frame[at + 1..])
}

/// The same, but only for files that are not of the compiler's libraries:
/// those are rarely here.
pub fn own_frame(line: &str) -> Option<(String, usize, usize)> {
    frame_location(line).filter(|(path, ..)| is_own(path))
}

fn is_own(path: &str) -> bool {
    !FOREIGN.iter().any(|part| path.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_say_what_is_wrong() {
        let title = |line| report_title(line).unwrap_or_default();
        assert_eq!(title("==1==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x11 at pc 0x7f"), "heap-buffer-overflow");
        assert_eq!(title("==1==ERROR: AddressSanitizer: SEGV on unknown address 0x0"), "SEGV");
        assert_eq!(title("WARNING: ThreadSanitizer: data race (pid=9)"), "data race");
        assert_eq!(title("Direct leak of 40 byte(s) in 1 object(s) allocated from:"), "memory leak of 40 byte(s)");
        assert_eq!(title("==1==ERROR: LeakSanitizer: detected memory leaks"), "");
        assert_eq!(title("SUMMARY: AddressSanitizer: heap-buffer-overflow /w/a.c:5:3 in main"), "");
    }

    #[test]
    fn frames_lead_to_the_source() {
        assert_eq!(frame_location("    #0 0x55d in main /w/my app/a.c:5:3"), Some(("/w/my app/a.c".into(), 5, 3)));
        assert_eq!(frame_location("    #1 0x7f in main C:\\w\\main.cpp:8"), Some(("C:\\w\\main.cpp".into(), 8, 1)));
        assert_eq!(frame_location("    #0 worker /w/t.c:7:9 (app+0x4f1)"), Some(("/w/t.c".into(), 7, 9)));
        assert_eq!(frame_location("    #5 0x7f  (C:\\WINDOWS\\KERNEL32.DLL+0x18002dda6)"), None);
        assert_eq!(frame_location("#include /w/a.c:3"), None);
        assert_eq!(own_frame("#4 0x7f in invoke_main D:\\a\\_work\\1\\s\\src\\vctools\\crt\\exe_common.inl:78"), None);
        assert!(is_own("/w/a.c") && !is_own("D:\\a\\_work\\1\\s\\src\\vctools\\crt\\exe_main.cpp"));
    }
}
