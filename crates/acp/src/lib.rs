//! Agent Client Protocol client: lets the IDE host an external coding
//! agent (JSON-RPC, one message per line). A transport-independent state
//! machine: the owner feeds it the agent's messages and sends what it emits.

mod client;

pub use client::{AcpEvent, AcpOutbox, AgentClient, McpServerSpec, PermissionOption, PlanEntry};
