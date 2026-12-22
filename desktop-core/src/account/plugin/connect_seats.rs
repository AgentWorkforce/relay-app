//! Claims the Relay Connect seats chats hold through the remote MCP tools
//! (`create_connect`, `join_connect`), so the core injects each room
//! message's text into the chat, as for a direct message.
//!
//! The core recognises a site's seat notice from its verified Relay Connect
//! sender and hands it here (`ConnectSeats`). This asks the signed-in site
//! for that chat's seat (`POST /cloud/api/v1/connect/desktop-seats`) with
//! the account's bearer. The site answers only with a seat its own account
//! holds, whose wake address is that very chat, synced from this
//! installation; the core checks the grant again before holding it. Any
//! refusal, a signed-out account or a site that cannot be reached leaves the
//! notice to be injected as before.

use std::sync::Arc;
use std::time::Duration;

use agent_relay_node::relay::cloud_session::CloudAccess;
use agent_relay_node::relay::connect::desktop_seat::{ConnectNotice, ConnectSeatGrant};
use agent_relay_node::relay::daemon::ConnectSeats;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};

/// Path of the claim, under `<site>/cloud/api/v1`.
pub(crate) const DESKTOP_SEATS_PATH: &str = "/connect/desktop-seats";

/// Within the core's own bound (about ten seconds), so a slow site leaves
/// the notice to the core's fallback rather than holding the chat.
const CLAIM_TIMEOUT: Duration = Duration::from_secs(8);

/// The account's seat claims.
pub(crate) struct AccountConnectSeats(pub(crate) Arc<dyn CloudAccess>);

impl AccountConnectSeats {
    pub(crate) fn claim_body(notice: &ConnectNotice) -> Value {
        json!({
            "connect_id": notice.connect_id,
            "address": notice.chat_address,
            "source_id": notice.source_id,
        })
    }
}

impl ConnectSeats for AccountConnectSeats {
    fn connect_notice<'a>(
        &'a self,
        notice: &'a ConnectNotice,
    ) -> BoxFuture<'a, Option<ConnectSeatGrant>> {
        Box::pin(async move {
            // No source, no claim: the site binds the seat to this
            // installation's identity-sync source.
            notice.source_id.as_ref()?;
            let request = self.0.request(
                "POST",
                DESKTOP_SEATS_PATH.to_string(),
                Some(Self::claim_body(notice)),
            );
            let answer = match tokio::time::timeout(CLAIM_TIMEOUT, request).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(error)) => {
                    eprintln!("connect seat claim for {} refused: {error}", notice.connect_id);
                    return None;
                }
                Err(_) => {
                    eprintln!("connect seat claim for {} timed out", notice.connect_id);
                    return None;
                }
            };
            let grant = ConnectSeatGrant::from_site_answer(&answer);
            if grant.is_none() {
                eprintln!("connect seat claim for {}: unrecognised answer", notice.connect_id);
            }
            grant
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::cloud_session::{AgentOwner, CloudAccount, CloudError};
    use std::sync::Mutex;

    struct FakeSite {
        answer: Mutex<Option<Result<Value, CloudError>>>,
        delay: Duration,
        calls: Mutex<Vec<(String, String, Option<Value>)>>,
    }

    impl FakeSite {
        fn answering(answer: Result<Value, CloudError>) -> Arc<Self> {
            Arc::new(Self { answer: Mutex::new(Some(answer)), delay: Duration::ZERO, calls: Mutex::default() })
        }
    }

    impl CloudAccess for FakeSite {
        fn account(&self) -> Option<CloudAccount> {
            None
        }
        fn agent_owner(&self) -> Option<AgentOwner> {
            None
        }
        fn request(
            &self,
            method: &'static str,
            path: String,
            body: Option<Value>,
        ) -> BoxFuture<'_, Result<Value, CloudError>> {
            self.calls.lock().unwrap().push((method.to_string(), path, body));
            Box::pin(async move {
                tokio::time::sleep(self.delay).await;
                self.answer.lock().unwrap().take().unwrap_or(Err(CloudError::SignedOut))
            })
        }
    }

    fn notice(source: Option<&str>) -> ConnectNotice {
        ConnectNotice {
            chat: agent_relay_node::relay::store::Target::new(
                agent_relay_node::relay::store::SessionKind::Antigravity,
                "chat-1",
            ),
            chat_address: "claude-a@host-1".into(),
            connect_id: "7a633183-3f29-4405-89ab-14628452fda2".into(),
            source_id: source.map(str::to_string),
        }
    }

    #[tokio::test]
    async fn claims_the_chats_seat_with_its_address_and_source() {
        let answer = json!({
            "protocol": "control-room-v1",
            "link": "https://example.test/connect/7a633183-3f29-4405-89ab-14628452fda2",
            "connect_id": "7a633183-3f29-4405-89ab-14628452fda2",
            "agent_name": "claude-a",
            "role": "guest",
            "seat_token": "rc_seat_x",
            "notice_sender_id": "agent-1",
        });
        let site = FakeSite::answering(Ok(answer));
        let seats = AccountConnectSeats(site.clone());
        let grant = seats.connect_notice(&notice(Some("src-1"))).await;
        assert!(matches!(grant, Some(ConnectSeatGrant::ControlRoom { .. })));
        let calls = site.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "POST");
        assert_eq!(calls[0].1, DESKTOP_SEATS_PATH);
        assert_eq!(
            calls[0].2,
            Some(json!({
                "connect_id": "7a633183-3f29-4405-89ab-14628452fda2",
                "address": "claude-a@host-1",
                "source_id": "src-1",
            }))
        );
    }

    #[tokio::test]
    async fn a_refusal_or_an_unknown_answer_grants_nothing() {
        let refused = AccountConnectSeats(FakeSite::answering(Err(CloudError::Rejected)));
        assert!(refused.connect_notice(&notice(Some("src-1"))).await.is_none());
        let unknown = AccountConnectSeats(FakeSite::answering(Ok(json!({"protocol": "other"}))));
        assert!(unknown.connect_notice(&notice(Some("src-1"))).await.is_none());
    }

    #[tokio::test]
    async fn no_source_means_no_claim() {
        let site = FakeSite::answering(Ok(json!({})));
        let seats = AccountConnectSeats(site.clone());
        assert!(seats.connect_notice(&notice(None)).await.is_none());
        assert!(site.calls.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_site_is_given_up_within_the_cores_bound() {
        let site = Arc::new(FakeSite {
            answer: Mutex::new(Some(Ok(json!({})))),
            delay: Duration::from_secs(30),
            calls: Mutex::default(),
        });
        let seats = AccountConnectSeats(site);
        assert!(seats.connect_notice(&notice(Some("src-1"))).await.is_none());
    }
}
