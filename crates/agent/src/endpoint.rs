use crate::error::AgentError;
use serde::{Deserialize, Serialize};

/// Where a running instance listens; written to the user directory so the
/// stdio bridge and other local clients can find it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
    /// Process id of the instance, to tell stale files apart.
    pub pid: u32,
    /// Workspace root of the instance, if a folder is open.
    pub workspace: Option<String>,
}

impl Endpoint {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, AgentError> {
        serde_json::from_str(text).map_err(|error| AgentError::Other(format!("bad endpoint file: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let endpoint = Endpoint { port: 4711, token: "t".into(), pid: 9, workspace: Some("C:/w".into()) };
        assert_eq!(Endpoint::from_json(&endpoint.to_json()).unwrap(), endpoint);
        assert_eq!(endpoint.url(), "http://127.0.0.1:4711/mcp");
        assert!(Endpoint::from_json("{").is_err());
    }
}
