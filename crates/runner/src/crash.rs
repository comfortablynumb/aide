//! Places that are no error of their own: the panic of a Rust program,
//! the frames of a Go stack, what the notes of rustc are about.

use crate::problems::split_location;

/// Places inside the languages' own libraries are not on this computer.
const LIBRARIES: [&str; 2] = ["/rustc/", "\\rustc\\"];

/// The place named by a line such as `thread 'main' panicked at
/// src/main.rs:4:5:` or, in a Go stack, `/w/main.go:12 +0x1d`.
pub fn crash_place(line: &str) -> Option<(String, usize, usize)> {
    let place = match line.split_once("panicked at ") {
        Some((_, place)) => place.trim_end().trim_end_matches(':'),
        None => line.strip_prefix('\t').map(|frame| frame.split_once(" +0x").map_or(frame, |(place, _)| place)).filter(|place| place.contains(".go:"))?,
    };
    here(place)
}

/// The place that a note of rustc is about: `  --> src/lib.rs:2:5`, or
/// `  ::: src/lib.rs:2:5` for one more file of the same message.
pub fn note_place(line: &str) -> Option<(String, usize, usize)> {
    let line = line.trim_start();
    here(line.strip_prefix("--> ").or_else(|| line.strip_prefix("::: "))?.trim_end())
}

fn here(place: &str) -> Option<(String, usize, usize)> {
    split_location(place).filter(|(path, ..)| !LIBRARIES.iter().any(|library| path.starts_with(library)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panics_and_go_stacks_name_their_place() {
        assert_eq!(crash_place("thread 'a::b' (36136) panicked at src\\main.rs:26:9:"), Some(("src\\main.rs".into(), 26, 9)));
        assert_eq!(crash_place("thread 'main' panicked at /rustc/90b35a/library/core/src/panicking.rs:4:5:"), None);
        assert_eq!(crash_place("thread 'main' panicked at 'old style', src/main.rs"), None);
        assert_eq!(crash_place("\t/w/main.go:12 +0x1d"), Some(("/w/main.go".into(), 12, 1)));
        assert_eq!(crash_place("\tC:/my app/main.go:7"), Some(("C:/my app/main.go".into(), 7, 1)));
        assert_eq!(crash_place("main.main()"), None);
    }

    #[test]
    fn notes_of_the_compiler_name_their_place() {
        assert_eq!(note_place("  --> src/lib.rs:2:5"), Some(("src/lib.rs".into(), 2, 5)));
        assert_eq!(note_place("   ::: src\\main.rs:12:1"), Some(("src\\main.rs".into(), 12, 1)));
        assert_eq!(note_place("  --> /rustc/90b35a/library/core/src/option.rs:4:5"), None);
        assert_eq!([note_place("2 | a --> b"), note_place("  --> nowhere")], [None, None]);
    }
}
