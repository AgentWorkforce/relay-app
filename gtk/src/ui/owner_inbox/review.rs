//! A swipe or review button stages a snapshot; only Confirm sends a decision.
use super::*;
use crate::ui::widgets::{self, hbox, text, vbox, LabelStyle};
use agent_relay_desktop_core::contract::owner_inbox::{OwnerInboxItem, OwnerInboxKind};
use chrono::{DateTime, Utc};

#[derive(Clone, Debug)]
pub(super) struct Staged {
    pub item: OwnerInboxItem,
    pub decision: OwnerInboxDecision,
    identity: String,
}

pub(super) fn action_details(action: &serde_json::Value) -> String {
    match action {
        serde_json::Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

impl App {
    pub(super) fn stage_owner_inbox_decision(&self, id: &str, decision: OwnerInboxDecision) {
        let item = self.with_state(|state| {
            let data = &state.owner_inbox;
            data.item(id)
                .filter(|item| item.kind == OwnerInboxKind::Approval)
                .filter(|_| data.sending.is_none())
                .cloned()
        });
        let (Some(item), Some(shell)) = (item, self.shell()) else {
            return;
        };
        let review = Staged {
            item,
            decision,
            identity: self.projects_identity(),
        };
        if !self.owner_review_matches(&review) {
            return;
        }
        self.update_state(|state| {
            state.owner_inbox.open_item(id);
        });
        shell.owner_inbox.review.replace(Some(review));
        self.render_owner_inbox();
    }

    pub(super) fn owner_review_matches(&self, review: &Staged) -> bool {
        review.identity == self.projects_identity()
            && self.with_state(|state| {
                state
                    .owner_inbox
                    .item(&review.item.request_id)
                    .is_some_and(|current| {
                        // Alert delivery is bookkeeping, not part of the request.
                        let mut request = current.clone();
                        request.alerted = review.item.alerted;
                        request == review.item
                    })
            })
    }

    fn review_unexpired(review: &Staged) -> bool {
        review.item.expires_at.as_ref().is_none_or(|text| {
            DateTime::parse_from_rfc3339(text).is_ok_and(|expiry| Utc::now() < expiry)
        })
    }

    pub(super) fn owner_inbox_review(&self, review: &Staged, sending: bool) -> gtk::Box {
        let root = vbox(12, &["card", "owner-approval-review"]);
        let approve = review.decision == OwnerInboxDecision::Approve;
        root.append(&text(
            if approve {
                "Review approval"
            } else {
                "Review denial"
            },
            &["row-title"],
        ));
        root.append(
            &text(
                &format!("Request: {}", review.item.request_id),
                &["caption"],
            )
            .copyable(),
        );
        if let Some(expiry) = &review.item.expires_at {
            root.append(&text(&format!("Expires: {expiry}"), &["caption"]));
        }
        let valid = self.owner_review_matches(review) && Self::review_unexpired(review);
        if !valid {
            root.append(
                &text(
                    "This request changed or expired. Read the current request before deciding.",
                    &["warning"],
                )
                .wrapped(),
            );
        }
        let actions = hbox(8, &[]);
        actions.append(&widgets::button(
            "Cancel",
            &["flat"],
            self.on(|app| {
                if let Some(shell) = app.shell() {
                    shell.owner_inbox.review.replace(None);
                }
                app.render_owner_inbox();
            }),
        ));
        let snapshot = review.clone();
        let confirm = widgets::button(
            if approve { "Approve" } else { "Deny" },
            &[if approve {
                "primary"
            } else {
                "destructive-action"
            }],
            self.on(move |app| {
                if app.owner_review_matches(&snapshot) && Self::review_unexpired(&snapshot) {
                    app.decide_owner_inbox(&snapshot.item.request_id, snapshot.decision);
                }
            }),
        );
        confirm.set_sensitive(valid && !sending);
        actions.append(&confirm);
        root.append(&actions);
        root
    }
}
