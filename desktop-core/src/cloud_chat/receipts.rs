//! What happened to each send the Orchestrator proposed or pushed: the saved
//! receipt, and the forms earlier macOS apps saved it in.

use agent_relay_node::relay::protocol::RpcError;
use agent_relay_node::relay::state::now_ms;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Swift's `Date` reference: 2001-01-01T00:00:00Z, in Unix seconds.
const APPLE_EPOCH_S: f64 = 978_307_200.0;

/// What happened to one send Skip proposed or pushed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unconfirmed"))]
pub enum ReceiptState {
    /// Recorded before dispatch; still so after a restart means in doubt.
    Sending,
    /// Relaycast accepted the message.
    Sent,
    /// The send failed or its outcome is unknown; `detail` says why.
    Unconfirmed,
}

/// A send's receipt, as saved and as the bridge reports it. A receipt
/// exists for every send ever started, so none is sent twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "StoredReceipt")]
pub struct SendReceipt {
    pub state: ReceiptState,
    /// The agent it went to.
    pub agent: Option<String>,
    pub detail: Option<String>,
    pub at_ms: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
struct TypedReceipt {
    state: ReceiptState,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    at_ms: Option<i64>,
}

/// The macOS app saved receipts as sentences (actions) or as
/// `{message, date, sent}` (pushes); both still read.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum StoredReceipt {
    Typed(TypedReceipt),
    MacPush {
        message: String,
        date: f64,
        sent: bool,
    },
    MacAction(String),
}

const UNCONFIRMED_PREFIX: &str = "Send could not be confirmed: ";

impl From<StoredReceipt> for SendReceipt {
    fn from(stored: StoredReceipt) -> SendReceipt {
        let from_sentence = |message: &str, sent: bool, at_ms: Option<i64>| {
            let agent = message
                .split_once('@')
                .map(|(_, rest)| rest.split(['.', ' ']).next().unwrap_or_default())
                .filter(|name| !name.is_empty())
                .map(String::from);
            if sent || message.starts_with("Sent to Relaycast") {
                SendReceipt {
                    state: ReceiptState::Sent,
                    agent,
                    detail: None,
                    at_ms,
                }
            } else if let Some(detail) = message.strip_prefix(UNCONFIRMED_PREFIX) {
                SendReceipt {
                    state: ReceiptState::Unconfirmed,
                    agent: None,
                    detail: Some(detail.into()),
                    at_ms,
                }
            } else {
                SendReceipt {
                    state: ReceiptState::Sending,
                    agent: None,
                    detail: None,
                    at_ms,
                }
            }
        };
        match stored {
            StoredReceipt::Typed(t) => SendReceipt {
                state: t.state,
                agent: t.agent,
                detail: t.detail,
                at_ms: t.at_ms,
            },
            StoredReceipt::MacPush {
                message,
                date,
                sent,
            } => from_sentence(
                &message,
                sent,
                Some(((date + APPLE_EPOCH_S) * 1000.0) as i64),
            ),
            StoredReceipt::MacAction(message) => from_sentence(&message, false, None),
        }
    }
}

impl SendReceipt {
    pub(super) fn sending() -> SendReceipt {
        SendReceipt {
            state: ReceiptState::Sending,
            agent: None,
            detail: None,
            at_ms: Some(now_ms()),
        }
    }

    pub(super) fn outcome(agent: &str, result: &Result<Option<String>, RpcError>) -> SendReceipt {
        let (state, detail) = match result {
            Ok(_) => (ReceiptState::Sent, None),
            Err(error) => (ReceiptState::Unconfirmed, Some(error.message.clone())),
        };
        SendReceipt {
            state,
            agent: Some(agent.into()),
            detail,
            at_ms: Some(now_ms()),
        }
    }
}
