use crate::http::{read_request, write_response, Request, Response};
use crate::protocol::{error_response, McpServer};
use serde_json::Value;
use std::io::{BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const MCP_PATH: &str = "/mcp";

/// The streamable HTTP endpoint: authentication and JSON-RPC framing.
pub struct HttpServer {
    mcp: McpServer,
    token: String,
}

impl HttpServer {
    pub fn new(mcp: McpServer, token: String) -> Self {
        Self { mcp, token }
    }

    /// Answers one HTTP request.
    pub fn respond(&self, request: &Request) -> Response {
        if request.path != MCP_PATH {
            return Response::text(404, "not found; the MCP endpoint is /mcp");
        }

        if !origin_is_local(request.header("origin")) {
            return Response::text(403, "requests from web origins are refused");
        }

        if request.header("authorization") != Some(format!("Bearer {}", self.token).as_str()) {
            return Response::text(401, "missing or wrong bearer token");
        }

        match request.method.as_str() {
            "POST" => self.post(&request.message.body),
            "DELETE" => Response::empty(200),
            _ => Response::text(405, "only POST is supported; this server does not open streams"),
        }
    }

    fn post(&self, body: &[u8]) -> Response {
        let Ok(message) = serde_json::from_slice::<Value>(body) else {
            return Response::json(error_response(Value::Null, -32700, "parse error").to_string());
        };
        let reply = match &message {
            Value::Array(batch) => {
                let replies: Vec<Value> = batch.iter().filter_map(|item| self.mcp.handle(item)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            single => self.mcp.handle(single),
        };

        match reply {
            Some(reply) => Response::json(reply.to_string()),
            None => Response::empty(202),
        }
    }

    /// Serves requests on one connection until it closes.
    pub fn handle_connection<S: Read + Write>(&self, stream: S) {
        let mut reader = BufReader::new(stream);

        while let Ok(Some(request)) = read_request(&mut reader) {
            let response = self.respond(&request);

            if write_response(reader.get_mut(), &response).is_err() || request.wants_close() {
                break;
            }
        }
    }
}

/// Browsers send `Origin`; anything but a loopback origin is a cross-site
/// request and is refused (DNS rebinding protection).
fn origin_is_local(origin: Option<&str>) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    let host = origin.split("://").nth(1).unwrap_or(origin);
    let host = host.rsplit_once(':').map_or(host, |(name, port)| if port.chars().all(|c| c.is_ascii_digit()) { name } else { host });
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Accepts connections on a background thread, one thread per connection.
pub fn serve(listener: TcpListener, server: Arc<HttpServer>) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let server = server.clone();
            std::thread::spawn(move || serve_stream(&server, stream));
        }
    });
}

fn serve_stream(server: &HttpServer, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    server.handle_connection(stream);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caller::ToolCaller;
    use crate::http::Message;
    use aide_tools::{Catalog, Level, ToolError};
    use serde_json::json;
    use std::io::Cursor;

    struct Nobody;

    impl ToolCaller for Nobody {
        fn call(&self, _: &str, _: Value) -> Result<Value, ToolError> {
            Ok(Value::Null)
        }
    }

    fn server() -> HttpServer {
        HttpServer::new(McpServer::new(Arc::new(Catalog::default()), Arc::new(Nobody), Level::Edit), "secret".into())
    }

    fn request(method: &str, headers: &[(&str, &str)], body: &str) -> Request {
        let headers = headers.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        Request { method: method.into(), path: "/mcp".into(), message: Message { start: String::new(), headers, body: body.as_bytes().to_vec() } }
    }

    const AUTH: (&str, &str) = ("authorization", "Bearer secret");

    #[test]
    fn requires_the_token_and_a_local_origin() {
        let server = server();
        assert_eq!(server.respond(&request("POST", &[], "{}")).status, 401);
        assert_eq!(server.respond(&request("POST", &[("authorization", "Bearer nope")], "{}")).status, 401);
        assert_eq!(server.respond(&request("POST", &[AUTH, ("origin", "https://evil.example")], "{}")).status, 403);
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(server.respond(&request("POST", &[AUTH, ("origin", "http://localhost:3000")], ping)).status, 200);
        assert_eq!(server.respond(&request("GET", &[AUTH], "")).status, 405);
    }

    #[test]
    fn answers_requests_batches_and_notifications() {
        let server = server();
        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }).to_string();
        let response = server.respond(&request("POST", &[AUTH], &ping));
        assert_eq!(serde_json::from_slice::<Value>(&response.body).unwrap()["id"], 1);
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
        assert_eq!(server.respond(&request("POST", &[AUTH], &note)).status, 202);
        let batch = format!("[{ping},{note}]");
        let response = server.respond(&request("POST", &[AUTH], &batch));
        assert_eq!(serde_json::from_slice::<Value>(&response.body).unwrap().as_array().unwrap().len(), 1);
        let garbage = server.respond(&request("POST", &[AUTH], "{"));
        assert_eq!(serde_json::from_slice::<Value>(&garbage.body).unwrap()["error"]["code"], -32700);
    }

    /// An in-memory duplex stream: reads scripted input, records output.
    struct Duplex {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Duplex {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl Write for Duplex {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn keeps_the_connection_alive_between_requests() {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }).to_string();
        let one = format!("POST /mcp HTTP/1.1\r\nAuthorization: Bearer secret\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        let mut duplex = Duplex { input: Cursor::new(format!("{one}{one}").into_bytes()), output: Vec::new() };
        server().handle_connection(&mut duplex);
        assert_eq!(String::from_utf8(duplex.output).unwrap().matches("HTTP/1.1 200 OK").count(), 2);
    }
}
