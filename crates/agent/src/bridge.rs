//! `aide mcp`: speaks MCP on stdin/stdout and forwards every message to the
//! running instance's HTTP endpoint.

use crate::endpoint::Endpoint;
use crate::error::AgentError;
use crate::http::read_message;
use crate::protocol::error_response;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

/// Delivers one JSON-RPC message; `None` when the server sent no body.
pub trait Poster {
    fn post(&self, body: &str) -> Result<Option<String>, AgentError>;
}

/// Posts to a running instance over loopback HTTP.
pub struct HttpPoster {
    pub endpoint: Endpoint,
}

impl Poster for HttpPoster {
    fn post(&self, body: &str) -> Result<Option<String>, AgentError> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.endpoint.port)).map_err(|error| AgentError::NoInstance(error.to_string()))?;
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.endpoint.token,
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body.as_bytes())?;
        let message = read_message(&mut BufReader::new(stream))?.ok_or_else(|| AgentError::Http("empty response".into()))?;

        if !message.start.contains(" 200 ") && !message.start.contains(" 202 ") {
            return Err(AgentError::Other(format!("{}: {}", message.start, String::from_utf8_lossy(&message.body))));
        }

        Ok((!message.body.is_empty()).then(|| String::from_utf8_lossy(&message.body).into_owned()))
    }
}

/// Forwards newline-delimited JSON-RPC from `input` and writes replies to
/// `output` until the input ends.
pub fn run_bridge(input: impl BufRead, mut output: impl Write, poster: &dyn Poster) -> Result<(), AgentError> {
    for line in input.lines() {
        let line = line?;

        if line.trim().is_empty() {
            continue;
        }

        let reply = match poster.post(&line) {
            Ok(reply) => reply,
            Err(error) => failure_reply(&line, &error),
        };

        if let Some(reply) = reply {
            writeln!(output, "{}", reply.replace('\n', " "))?;
            output.flush()?;
        }
    }

    Ok(())
}

/// A JSON-RPC error for a request that could not be delivered.
fn failure_reply(line: &str, error: &AgentError) -> Option<String> {
    let id = serde_json::from_str::<Value>(line).ok()?.get("id").cloned().filter(|id| !id.is_null())?;
    Some(error_response(id, -32000, &error.to_string()).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Echo;

    impl Poster for Echo {
        fn post(&self, body: &str) -> Result<Option<String>, AgentError> {
            if body.contains("notifications/") {
                return Ok(None);
            }

            if body.contains("boom") {
                return Err(AgentError::NoInstance("refused".into()));
            }

            Ok(Some(format!("{{\"echo\":\n{body}}}")))
        }
    }

    #[test]
    fn forwards_lines_and_reports_failures() {
        let input = "{\"id\":1,\"method\":\"ping\"}\n\n{\"method\":\"notifications/initialized\"}\n{\"id\":2,\"method\":\"boom\"}\n";
        let mut output = Vec::new();
        run_bridge(Cursor::new(input), &mut output, &Echo).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("{\"echo\": {\"id\":1"));
        assert!(lines[1].contains("-32000") && lines[1].contains("\"id\":2"));
    }
}
