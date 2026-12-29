//! Public metadata describing a remote enumeration pass.
use serde_json::Value;

/// What one connector's listing did, as the remote diagnostic records it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConnectorReport {
    pub connector: String,
    /// `listed`, `failed` or `unavailable`.
    pub state: String,
    #[serde(default)]
    pub sessions: usize,
    /// A plain reason for `failed` and `unavailable`; never provider detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When this connector was checked, in Unix milliseconds.
    #[serde(default)]
    pub at_ms: i64,
    /// Its most recent successful listing, retained across later failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_ms: Option<i64>,
}

/// What one enumeration pass did, per connector.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Enumeration {
    pub connectors: Vec<ConnectorReport>,
    /// The version that recorded it; none in records older than the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl Enumeration {
    pub fn rows(&self) -> usize {
        self.connectors.iter().map(|c| c.sessions).sum()
    }

    pub fn failed(&self) -> usize {
        self.connectors
            .iter()
            .filter(|c| c.state == "failed")
            .count()
    }

    pub fn json(&self) -> Value {
        serde_json::to_value(&self.connectors).unwrap_or(Value::Null)
    }
}
