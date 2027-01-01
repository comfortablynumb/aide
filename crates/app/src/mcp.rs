//! Wires the MCP server to the IDE: server threads send tool calls over a
//! channel, the UI thread runs them.

use crate::ide::Ide;
use aide_agent::{ChannelCaller, Endpoint, HttpServer, Job, McpServer};
use aide_tools::Level;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

const ENDPOINT_FILE: &str = "mcp.json";

/// How the MCP server is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpOptions {
    pub enabled: bool,
    /// Port on 127.0.0.1; 0 lets the system pick one.
    pub port: u16,
    /// Highest tool level agents may call.
    pub max_level: Level,
}

impl Default for McpOptions {
    fn default() -> Self {
        Self { enabled: true, port: 0, max_level: Level::Execute }
    }
}

/// The UI-thread end of a running MCP server.
pub struct McpLink {
    jobs: Receiver<Job>,
    max_level: Level,
    pub endpoint: Endpoint,
}

/// What a link needs besides the IDE: the bound port and the access token.
pub struct McpStart {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub options: McpOptions,
}

impl McpLink {
    /// Builds the server for an already bound port and records the endpoint
    /// in the user directory. The caller hands the server to its listener.
    pub fn start(ide: &mut Ide, start: McpStart, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(Self, Arc<HttpServer>), String> {
        let timeout = Duration::from_millis(crate::WAIT_TIMEOUT_MS + 5_000);
        let (caller, jobs) = ChannelCaller::new(wake, timeout);
        let mcp = McpServer::new(Arc::new(ide.registry().catalog()), Arc::new(caller), start.options.max_level);
        let server = Arc::new(HttpServer::new(mcp, start.token.clone()));
        let workspace = ide.workspace.as_ref().map(|workspace| workspace.root.clone());
        let endpoint = Endpoint { port: start.port, token: start.token, pid: start.pid, workspace };

        if let Some(path) = endpoint_path(ide) {
            let dir = ide.services.user_dir.clone().unwrap_or_default();
            ide.services.fs.create_dir_all(&dir).map_err(|error| error.to_string())?;
            ide.services.fs.write(&path, endpoint.to_json().as_bytes()).map_err(|error| error.to_string())?;
        }

        ide.set_status(format!("MCP server listening on {}", endpoint.url()));
        Ok((Self { jobs, max_level: start.options.max_level, endpoint }, server))
    }

    /// Runs every queued tool call.
    pub fn drain(&self, ide: &mut Ide) {
        while let Ok(job) = self.jobs.try_recv() {
            self.run_job(ide, job);
        }
    }

    /// Waits up to `timeout` for a call and runs it; false once all server
    /// threads are gone.
    pub fn wait(&self, ide: &mut Ide, timeout: Duration) -> bool {
        match self.jobs.recv_timeout(timeout) {
            Ok(job) => self.run_job(ide, job),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }

        true
    }

    /// Runs a tool; what it sets off in turn stays within its level.
    fn run_job(&self, ide: &mut Ide, job: Job) {
        let reply = job.reply;
        ide.os.trust.cap = Some(self.max_level);
        ide.call_tool(&job.tool, job.arguments, Box::new(move |result| drop(reply.send(result))));
        ide.os.trust.cap = None;
    }

    /// Removes the endpoint file if it still describes this instance.
    pub fn stop(&self, ide: &mut Ide) {
        let Some(path) = endpoint_path(ide) else {
            return;
        };
        let current = ide.services.fs.read_to_string(&path).ok().and_then(|text| Endpoint::from_json(&text).ok());

        if current.as_ref() == Some(&self.endpoint) {
            let _ = ide.services.fs.remove(&path);
        }
    }
}

fn endpoint_path(ide: &Ide) -> Option<String> {
    ide.services.user_dir.as_ref().map(|dir| format!("{dir}/{ENDPOINT_FILE}"))
}

/// Reads the endpoint a running instance recorded.
pub fn read_endpoint(ide_services: &crate::services::Services) -> Result<Endpoint, String> {
    let dir = ide_services.user_dir.as_ref().ok_or("no user directory is available")?;
    let text =
        ide_services.fs.read_to_string(&format!("{dir}/{ENDPOINT_FILE}")).map_err(|_| "no running AIDE instance was found; start `aide` first".to_string())?;
    Endpoint::from_json(&text).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;
    use serde_json::json;

    fn started() -> (Ide, McpLink) {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.txt", "hello")));
        ide.open_folder("/w").unwrap();
        let start = McpStart { port: 4000, token: "tok".into(), pid: 1, options: McpOptions::default() };
        let (link, _server) = McpLink::start(&mut ide, start, Arc::new(|| {})).unwrap();
        (ide, link)
    }

    #[test]
    fn records_and_removes_the_endpoint() {
        let (mut ide, link) = started();
        let recorded = read_endpoint(&ide.services).unwrap();
        assert_eq!(recorded, link.endpoint);
        assert_eq!(recorded.workspace.as_deref(), Some("/w"));
        link.stop(&mut ide);
        assert!(read_endpoint(&ide.services).is_err());
    }

    #[test]
    fn runs_queued_jobs_on_the_calling_thread() {
        let (mut ide, link) = started();
        let (reply, result) = std::sync::mpsc::channel();
        let (sender, jobs) = std::sync::mpsc::channel();
        sender.send(Job { tool: "files.read".into(), arguments: json!({ "path": "a.txt" }), reply }).unwrap();
        let link = McpLink { jobs, max_level: Level::Read, endpoint: link.endpoint };
        link.drain(&mut ide);
        assert_eq!(result.recv().unwrap(), Ok(json!("hello")));
    }
}
