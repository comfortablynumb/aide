//! A deliberately small HTTP/1.1 implementation: enough for JSON-RPC over
//! loopback, with explicit size limits.

use crate::error::AgentError;
use std::io::{BufRead, Read, Write};

const MAX_LINE: usize = 16 * 1024;
const MAX_HEADERS: usize = 100;
const MAX_BODY: usize = 64 * 1024 * 1024;

/// Start line, headers (names lower-cased) and body of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub start: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Message {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub message: Message,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.message.header(name)
    }

    pub fn wants_close(&self) -> bool {
        self.header("connection").is_some_and(|value| value.eq_ignore_ascii_case("close"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl Response {
    pub fn json(body: String) -> Self {
        Self { status: 200, content_type: "application/json", body: body.into_bytes() }
    }

    pub fn text(status: u16, body: &str) -> Self {
        Self { status, content_type: "text/plain; charset=utf-8", body: body.as_bytes().to_vec() }
    }

    pub fn empty(status: u16) -> Self {
        Self { status, content_type: "text/plain; charset=utf-8", body: Vec::new() }
    }
}

/// Reads one message; `None` when the peer closed the connection cleanly.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Message>, AgentError> {
    let Some(start) = read_line(reader)? else {
        return Ok(None);
    };
    let mut headers = Vec::new();

    loop {
        let line = read_line(reader)?.ok_or_else(|| AgentError::Http("connection closed inside the headers".into()))?;

        if line.is_empty() {
            break;
        }

        if headers.len() >= MAX_HEADERS {
            return Err(AgentError::Http("too many headers".into()));
        }

        let (name, value) = line.split_once(':').ok_or_else(|| AgentError::Http(format!("bad header `{line}`")))?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }

    let mut message = Message { start, headers, body: Vec::new() };
    message.body = read_body(reader, &message)?;
    Ok(Some(message))
}

fn read_body(reader: &mut impl BufRead, message: &Message) -> Result<Vec<u8>, AgentError> {
    let length = match message.header("content-length") {
        Some(value) => value.parse::<usize>().map_err(|_| AgentError::Http("bad Content-Length".into()))?,
        None => 0,
    };

    if length > MAX_BODY {
        return Err(AgentError::Http("the body is too large".into()));
    }

    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(body)
}

fn read_line(reader: &mut impl BufRead) -> Result<Option<String>, AgentError> {
    let mut bytes = Vec::new();
    let read = reader.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut bytes)?;

    if read == 0 {
        return Ok(None);
    }

    if bytes.len() > MAX_LINE {
        return Err(AgentError::Http("a header line is too long".into()));
    }

    let text = String::from_utf8(bytes).map_err(|_| AgentError::Http("headers are not UTF-8".into()))?;
    Ok(Some(text.trim_end_matches(['\r', '\n']).to_string()))
}

/// Reads one request; `None` when the client closed the connection.
pub fn read_request(reader: &mut impl BufRead) -> Result<Option<Request>, AgentError> {
    let Some(message) = read_message(reader)? else {
        return Ok(None);
    };
    let mut parts = message.start.split_whitespace();

    match (parts.next(), parts.next()) {
        (Some(method), Some(path)) => Ok(Some(Request { method: method.to_string(), path: path.to_string(), message })),
        _ => Err(AgentError::Http(format!("bad request line `{}`", message.start))),
    }
}

pub fn write_response(writer: &mut impl Write, response: &Response) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len()
    );
    writer.write_all(head.as_bytes())?;
    writer.write_all(&response.body)?;
    writer.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_requests_back_to_back() {
        let raw = "POST /mcp HTTP/1.1\r\nContent-Length: 2\r\nX-Thing:  a b \r\n\r\n{}GET /x HTTP/1.1\r\n\r\n";
        let mut reader = Cursor::new(raw.as_bytes());
        let first = read_request(&mut reader).unwrap().unwrap();
        assert_eq!((first.method.as_str(), first.path.as_str()), ("POST", "/mcp"));
        assert_eq!(first.message.body, b"{}");
        assert_eq!(first.header("x-thing"), Some("a b"));
        let second = read_request(&mut reader).unwrap().unwrap();
        assert_eq!(second.method, "GET");
        assert!(read_request(&mut reader).unwrap().is_none());
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(read_request(&mut Cursor::new(b"POST /mcp HTTP/1.1\r\nContent-Length: nope\r\n\r\n".as_slice())).is_err());
        assert!(read_request(&mut Cursor::new(b"POST /mcp HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc".as_slice())).is_err());
        assert!(read_request(&mut Cursor::new(b"nonsense\r\n\r\n".as_slice())).is_err());
    }

    #[test]
    fn writes_a_response_that_parses_back() {
        let mut bytes = Vec::new();
        write_response(&mut bytes, &Response::json("{\"a\":1}".into())).unwrap();
        let message = read_message(&mut Cursor::new(bytes)).unwrap().unwrap();
        assert_eq!(message.start, "HTTP/1.1 200 OK");
        assert_eq!(message.body, b"{\"a\":1}");
    }
}
