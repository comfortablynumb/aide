//! Agent access to the IDE: a Model Context Protocol server over streamable
//! HTTP on loopback, and a stdio bridge for clients that spawn a process.
//!
//! The full tool catalogue stays out of the client's context: `tools/list`
//! returns five meta-tools through which toolsets are discovered on demand.

mod bridge;
mod caller;
mod endpoint;
mod error;
mod http;
mod meta;
mod protocol;
mod server;

pub use bridge::{run_bridge, HttpPoster, Poster};
pub use caller::{ChannelCaller, Job, ToolCaller};
pub use endpoint::Endpoint;
pub use error::AgentError;
pub use http::{read_message, read_request, write_response, Message, Request, Response};
pub use protocol::{McpServer, PROTOCOL_VERSION};
pub use server::{serve, HttpServer};
