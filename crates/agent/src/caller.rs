use aide_tools::ToolError;
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Executes IDE tools on behalf of an agent.
pub trait ToolCaller: Send + Sync {
    fn call(&self, tool: &str, arguments: Value) -> Result<Value, ToolError>;
}

/// A tool call travelling from a server thread to the UI thread.
pub struct Job {
    pub tool: String,
    pub arguments: Value,
    pub reply: Sender<Result<Value, ToolError>>,
}

/// Sends calls over a channel and wakes the UI thread to run them.
pub struct ChannelCaller {
    jobs: Mutex<Sender<Job>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    timeout: Duration,
}

impl ChannelCaller {
    /// Returns the caller and the receiving end the UI thread drains.
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>, timeout: Duration) -> (Self, Receiver<Job>) {
        let (jobs, receiver) = channel();
        (Self { jobs: Mutex::new(jobs), wake, timeout }, receiver)
    }
}

impl ToolCaller for ChannelCaller {
    fn call(&self, tool: &str, arguments: Value) -> Result<Value, ToolError> {
        let (reply, result) = channel();
        let job = Job { tool: tool.to_string(), arguments, reply };
        let sent = self.jobs.lock().map_err(|_| ToolError::failed("the IDE is shutting down"))?.send(job);
        sent.map_err(|_| ToolError::failed("the IDE is shutting down"))?;
        (self.wake)();
        result.recv_timeout(self.timeout).unwrap_or_else(|_| Err(ToolError::Timeout(format!("`{tool}` did not answer"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_a_call_through_the_channel() {
        let (caller, jobs) = ChannelCaller::new(Arc::new(|| {}), Duration::from_secs(5));
        let worker = std::thread::spawn(move || {
            let job = jobs.recv().unwrap();
            job.reply.send(Ok(json!({ "echo": job.tool }))).unwrap();
        });
        assert_eq!(caller.call("ui.layout", Value::Null), Ok(json!({ "echo": "ui.layout" })));
        worker.join().unwrap();
    }

    #[test]
    fn times_out_when_nobody_answers() {
        let (caller, _jobs) = ChannelCaller::new(Arc::new(|| {}), Duration::from_millis(10));
        assert!(matches!(caller.call("x.y", Value::Null), Err(ToolError::Timeout(_))));
    }
}
