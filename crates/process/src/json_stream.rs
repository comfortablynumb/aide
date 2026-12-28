//! JSON messages over a child's stdio, either `Content-Length` framed (the
//! Language Server and Debug Adapter protocols) or one per line (the Agent
//! Client Protocol).

use crate::lines::spawn_line_reader;
use crate::spec::SharedChild;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

const MAX_MESSAGE: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Message(Value),
    /// A line the program wrote to its standard error.
    Stderr(String),
    /// The program closed its output; no more messages will come.
    Closed,
}

/// How messages are delimited on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    ContentLength,
    Lines,
}

impl Framing {
    fn write(self, writer: &mut impl Write, message: &Value) -> std::io::Result<()> {
        match self {
            Framing::ContentLength => write_frame(writer, message),
            Framing::Lines => write_line(writer, message),
        }
    }

    fn read(self, reader: &mut impl BufRead) -> Option<Value> {
        match self {
            Framing::ContentLength => read_frame(reader),
            Framing::Lines => read_line(reader),
        }
    }
}

pub type StreamSink = Arc<dyn Fn(StreamEvent) + Send + Sync>;

/// Writes one framed message.
pub fn write_frame(writer: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let body = message.to_string();
    write_whole(writer, format!("Content-Length: {}\r\n\r\n{body}", body.len()))
}

/// In one piece, so that a pipe is written to once per message.
fn write_whole(writer: &mut impl Write, text: String) -> std::io::Result<()> {
    writer.write_all(text.as_bytes())?;
    writer.flush()
}

/// Reads one framed message; `None` at end of input or on a broken frame.
pub fn read_frame(reader: &mut impl BufRead) -> Option<Value> {
    let mut length = None;

    loop {
        let mut line = String::new();

        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }

        let line = line.trim_end();

        if line.is_empty() {
            break;
        }

        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().ok();
        }
    }

    let length = length.filter(|length| *length <= MAX_MESSAGE)?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// Writes one message as a single line.
pub fn write_line(writer: &mut impl Write, message: &Value) -> std::io::Result<()> {
    write_whole(writer, format!("{message}\n"))
}

/// Reads the next line holding a JSON object, skipping anything else;
/// `None` at end of input.
pub fn read_line(reader: &mut impl BufRead) -> Option<Value> {
    loop {
        let mut line = String::new();

        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }

        if let Ok(value @ Value::Object(_)) = serde_json::from_str(line.trim()) {
            return Some(value);
        }
    }
}

/// A program spoken to in framed JSON. Reading and writing happen on
/// background threads; `send` never blocks the caller.
pub struct JsonStream {
    outgoing: Mutex<Sender<Value>>,
    child: SharedChild,
}

impl JsonStream {
    /// Starts a `Content-Length` framed stream.
    pub fn start(child: SharedChild, sink: StreamSink) -> Self {
        Self::start_with(child, sink, Framing::ContentLength)
    }

    pub fn start_with(child: SharedChild, sink: StreamSink, framing: Framing) -> Self {
        let (outgoing, queue) = channel::<Value>();

        if let Some(mut stdin) = child.take_stdin() {
            std::thread::spawn(move || {
                for message in queue {
                    if framing.write(&mut stdin, &message).is_err() {
                        break;
                    }
                }
            });
        }

        if let Some(stderr) = child.take_stderr() {
            let sink = sink.clone();
            spawn_line_reader(stderr, move |line| sink(StreamEvent::Stderr(line)));
        }

        if let Some(stdout) = child.take_stdout() {
            std::thread::spawn(move || pump(stdout, &sink, framing));
        }

        Self { outgoing: Mutex::new(outgoing), child }
    }

    pub fn send(&self, message: Value) {
        if let Ok(outgoing) = self.outgoing.lock() {
            let _ = outgoing.send(message);
        }
    }

    pub fn kill(&self) {
        self.child.kill();
    }
}

fn pump(stdout: Box<dyn Read + Send>, sink: &StreamSink, framing: Framing) {
    let mut reader = BufReader::new(stdout);

    while let Some(message) = framing.read(&mut reader) {
        sink(StreamEvent::Message(message));
    }

    sink(StreamEvent::Closed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{MockChild, MockRun};
    use serde_json::json;
    use std::io::Cursor;

    fn framed(messages: &[Value]) -> Vec<u8> {
        let mut bytes = Vec::new();
        messages.iter().for_each(|message| write_frame(&mut bytes, message).unwrap());
        bytes
    }

    #[test]
    fn lines_round_trip_and_skip_noise() {
        let mut bytes = b"starting up...\n\n".to_vec();
        write_line(&mut bytes, &json!({ "id": 1 })).unwrap();
        bytes.extend_from_slice(b"[1, 2]\n");
        write_line(&mut bytes, &json!({ "id": 2 })).unwrap();
        let mut reader = Cursor::new(bytes);
        assert_eq!(read_line(&mut reader), Some(json!({ "id": 1 })));
        assert_eq!(read_line(&mut reader), Some(json!({ "id": 2 })));
        assert_eq!(read_line(&mut reader), None);
    }

    #[test]
    fn frames_round_trip() {
        let bytes = framed(&[json!({ "id": 1 }), json!({ "text": "héllo" })]);
        let mut reader = Cursor::new(bytes);
        assert_eq!(read_frame(&mut reader), Some(json!({ "id": 1 })));
        assert_eq!(read_frame(&mut reader), Some(json!({ "text": "héllo" })));
        assert_eq!(read_frame(&mut reader), None);
        assert_eq!(read_frame(&mut Cursor::new(b"Content-Length: 99\r\n\r\n{}".to_vec())), None);
    }

    #[test]
    fn streams_messages_both_ways() {
        let stdout = String::from_utf8(framed(&[json!({ "hello": true })])).unwrap();
        let child = Arc::new(MockChild::new(MockRun { stdout, stderr: "warming up\n".into(), ..Default::default() }));
        let (sender, events) = channel();
        let sender = Mutex::new(sender);
        let stream = JsonStream::start(child.clone(), Arc::new(move |event| drop(sender.lock().unwrap().send(event))));
        stream.send(json!({ "ping": 1 }));
        let mut seen: Vec<StreamEvent> = events.iter().take(3).collect();
        seen.sort_by_key(|event| matches!(event, StreamEvent::Closed));
        assert!(seen.contains(&StreamEvent::Message(json!({ "hello": true }))));
        assert!(seen.contains(&StreamEvent::Stderr("warming up".into())));
        assert_eq!(seen.last(), Some(&StreamEvent::Closed));

        for _ in 0..200 {
            if !child.stdin.lock().unwrap().is_empty() {
                break;
            }

            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        assert_eq!(String::from_utf8(child.stdin.lock().unwrap().clone()).unwrap(), "Content-Length: 10\r\n\r\n{\"ping\":1}");
    }
}
