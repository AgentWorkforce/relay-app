//! Desktop's typed projection of the sender snapshot returned by Relay Core
//! `messages.sentDeliveries` at 778819081594d4d7258e4bedd7b3c7af48c0815c.
//! The authenticated Core caller supplies the original immutable IDs. This
//! payload does not contain sender/workspace authority or native read proof.

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct SentDeliveries {
    pub message_id: String,
    pub deliveries: Vec<Delivery>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Delivery {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub status: RawStatus,
    pub state: DeliveryState,
    pub created_at: String,
    pub delivered_at: Option<String>,
    pub accepted_at: Option<String>,
    pub acked_at: Option<String>,
    pub read_at: Option<String>,
    pub replied_at: Option<String>,
    pub reply_message_id: Option<String>,
    pub dead_lettered_at: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RawStatus {
    Queued,
    Delivered,
    Acked,
    Failed,
    DeadLettered,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    Queued,
    Delivered,
    Consumed,
    Replied,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Unknown,
    Confirmed,
}

/// A status for exactly one delivery, under the original sender's Core
/// credential. `read_at` can be inserted by legacy ACK, so it is never
/// promoted to explicit read here. `accepted_at` has no attested native turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SenderReceipt {
    pub message_id: String,
    pub delivery_id: String,
    pub recipient_agent_id: String,
    pub state: DeliveryState,
    pub native_acceptance: Evidence,
    pub explicit_read: Evidence,
    pub linked_reply_message_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    EmptyScope,
    MessageMismatch,
    RecipientMismatch,
    DuplicateDelivery,
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::EmptyScope => "sender receipt scope contains a blank ID",
            Self::MessageMismatch => "sender receipt message ID does not match",
            Self::RecipientMismatch => "sender receipt recipient ID does not match",
            Self::DuplicateDelivery => "sender receipt delivery ID is duplicated",
        })
    }
}

impl std::error::Error for ProjectionError {}

impl SentDeliveries {
    /// A missing row is inconclusive: the endpoint caps snapshots at 500 rows
    /// and has no cursor. The caller must not resend the original message.
    pub fn for_original_delivery(
        &self,
        message_id: &str,
        delivery_id: &str,
        recipient_agent_id: &str,
    ) -> Result<Option<SenderReceipt>, ProjectionError> {
        if [
            message_id,
            delivery_id,
            recipient_agent_id,
            &self.message_id,
        ]
        .iter()
        .any(|id| id.trim().is_empty())
        {
            return Err(ProjectionError::EmptyScope);
        }
        if self.message_id != message_id {
            return Err(ProjectionError::MessageMismatch);
        }
        let mut matches = self.deliveries.iter().filter(|row| row.id == delivery_id);
        let Some(row) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err(ProjectionError::DuplicateDelivery);
        }
        if row.agent_id != recipient_agent_id {
            return Err(ProjectionError::RecipientMismatch);
        }
        Ok(Some(SenderReceipt {
            message_id: self.message_id.clone(),
            delivery_id: row.id.clone(),
            recipient_agent_id: row.agent_id.clone(),
            state: row.state,
            native_acceptance: Evidence::Unknown,
            explicit_read: Evidence::Unknown,
            linked_reply_message_id: (row.state == DeliveryState::Replied)
                .then(|| row.reply_message_id.clone())
                .flatten(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str = "msg-original";
    const DELIVERY: &str = "delivery-original";
    const RECIPIENT: &str = "agent-original";

    fn snapshot(status: &str, state: &str, read_at: Option<&str>) -> SentDeliveries {
        let value = serde_json::json!({
            "message_id": MESSAGE,
            "deliveries": [{
                "id": DELIVERY, "agent_id": RECIPIENT, "agent_name": "renamable display",
                "status": status, "state": state, "created_at": "2026-11-30T00:00:00Z",
                "delivered_at": null, "accepted_at": "2026-11-30T00:00:01Z",
                "acked_at": null, "read_at": read_at, "replied_at": null,
                "reply_message_id": null, "dead_lettered_at": null, "error": null
            }]
        });
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn queued_after_recipient_kill_has_no_native_or_read_evidence() {
        let receipt = snapshot("queued", "queued", None)
            .for_original_delivery(MESSAGE, DELIVERY, RECIPIENT)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.state, DeliveryState::Queued);
        assert_eq!(receipt.native_acceptance, Evidence::Unknown);
        assert_eq!(receipt.explicit_read, Evidence::Unknown);
    }

    #[test]
    fn legacy_ack_read_marker_does_not_claim_explicit_read() {
        let receipt = snapshot("acked", "consumed", Some("2026-11-30T00:00:02Z"))
            .for_original_delivery(MESSAGE, DELIVERY, RECIPIENT)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.state, DeliveryState::Consumed);
        assert_eq!(receipt.native_acceptance, Evidence::Unknown);
        assert_eq!(receipt.explicit_read, Evidence::Unknown);
    }

    #[test]
    fn exact_original_ids_are_required_and_absence_is_inconclusive() {
        let snapshot = snapshot("delivered", "queued", None);
        let receipt = snapshot
            .for_original_delivery(MESSAGE, DELIVERY, RECIPIENT)
            .unwrap()
            .unwrap();
        // A host write can change raw status before derived delivery moves.
        assert_eq!(receipt.state, DeliveryState::Queued);
        assert_eq!(receipt.native_acceptance, Evidence::Unknown);
        assert_eq!(
            snapshot.for_original_delivery("different", DELIVERY, RECIPIENT),
            Err(ProjectionError::MessageMismatch)
        );
        assert_eq!(
            snapshot.for_original_delivery(MESSAGE, DELIVERY, "renamed-agent"),
            Err(ProjectionError::RecipientMismatch)
        );
        assert_eq!(
            snapshot.for_original_delivery(MESSAGE, "missing", RECIPIENT),
            Ok(None)
        );
    }

    #[test]
    fn duplicate_delivery_id_is_not_projected() {
        let mut snapshot = snapshot("queued", "queued", None);
        snapshot.deliveries.push(snapshot.deliveries[0].clone());
        assert_eq!(
            snapshot.for_original_delivery(MESSAGE, DELIVERY, RECIPIENT),
            Err(ProjectionError::DuplicateDelivery)
        );
    }

    #[test]
    fn blank_scope_ids_cannot_match_even_when_the_wire_row_is_blank() {
        let mut blank_wire = snapshot("queued", "queued", None);
        blank_wire.message_id.clear();
        blank_wire.deliveries[0].id.clear();
        blank_wire.deliveries[0].agent_id.clear();
        assert_eq!(
            blank_wire.for_original_delivery("", "", ""),
            Err(ProjectionError::EmptyScope)
        );

        let snapshot = snapshot("queued", "queued", None);
        for scope in [
            (" ", DELIVERY, RECIPIENT),
            (MESSAGE, " ", RECIPIENT),
            (MESSAGE, DELIVERY, " "),
        ] {
            assert_eq!(
                snapshot.for_original_delivery(scope.0, scope.1, scope.2),
                Err(ProjectionError::EmptyScope)
            );
        }
    }

    #[test]
    fn absence_from_a_full_snapshot_is_still_inconclusive() {
        let template = snapshot("queued", "queued", None).deliveries[0].clone();
        let mut full = SentDeliveries {
            message_id: MESSAGE.into(),
            deliveries: Vec::new(),
        };
        for index in 0..500 {
            let mut row = template.clone();
            row.id = format!("other-{index}");
            row.agent_id = format!("other-recipient-{index}");
            full.deliveries.push(row);
        }
        assert_eq!(
            full.for_original_delivery(MESSAGE, DELIVERY, RECIPIENT),
            Ok(None)
        );
    }

    #[test]
    fn only_a_linked_reply_is_projected() {
        let mut snapshot = snapshot("acked", "replied", None);
        snapshot.deliveries[0].reply_message_id = Some("reply-exact".into());
        let receipt = snapshot
            .for_original_delivery(MESSAGE, DELIVERY, RECIPIENT)
            .unwrap()
            .unwrap();
        assert_eq!(
            receipt.linked_reply_message_id.as_deref(),
            Some("reply-exact")
        );
        assert_eq!(receipt.explicit_read, Evidence::Unknown);
    }
}
