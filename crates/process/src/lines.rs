use std::io::{BufRead, BufReader, Read};
use std::thread::JoinHandle;

/// Calls `sink` for every line of `reader`, without the line terminator.
/// Invalid UTF-8 is replaced, so binary noise cannot stall a build log.
pub fn read_lines(reader: impl Read, mut sink: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();

    while let Ok(read) = reader.read_until(b'\n', &mut bytes) {
        if read == 0 {
            break;
        }

        let text = String::from_utf8_lossy(&bytes);
        sink(text.trim_end_matches(['\r', '\n']).to_string());
        bytes.clear();
    }
}

/// Reads lines on a new thread.
pub fn spawn_line_reader(reader: Box<dyn Read + Send>, sink: impl FnMut(String) + Send + 'static) -> JoinHandle<()> {
    std::thread::spawn(move || read_lines(reader, sink))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_and_survives_bad_utf8() {
        let mut lines = Vec::new();
        read_lines(&b"one\r\ntwo\n\xff!\nlast"[..], |line| lines.push(line));
        assert_eq!(lines, ["one", "two", "\u{fffd}!", "last"]);
    }
}
