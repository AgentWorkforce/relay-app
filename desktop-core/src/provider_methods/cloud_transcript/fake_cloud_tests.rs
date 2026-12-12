//! What the local Skip assistant is told of a Cloud session, from a fake
//! Cloud answering with synthetic sessions only: no network, no real data.

use super::*;
use crate::contract::cloud_transcript::{Fact, Generation, Visibility};
use crate::skip_panel::local::{prompt, with_cloud, CLOUD_WITHHELD};
use agent_relay_node::relay::cloud_session::{AgentOwner, CloudAccount};
use futures_util::future::BoxFuture;
use std::sync::Mutex;

const WORKSPACE: &str = "ws-synthetic-signed-in";
const SESSION: &str = "sess-7f3e-synthetic";

/// Everything of a session that must not reach the assistant.
const SECRETS: &[&str] = &[
    SESSION,
    "sess-other-synthetic",
    "TRANSCRIPT-SECRET",
    "OTHER-TRANSCRIPT",
    "evt-SECRET",
    "cur-SECRET",
    "TITLE-SECRET",
    "OWNER-SECRET",
    "PROJECT-SECRET",
    "REPO-SECRET",
    "BRANCH-SECRET",
    "MACHINE-SECRET",
];

/// Cloud answering one request, recording what it was asked.
struct FakeCloud {
    signed_in: bool,
    answer: Mutex<Option<Result<Value, CloudError>>>,
    asked: Mutex<Vec<String>>,
}

impl FakeCloud {
    fn answering(answer: Result<Value, CloudError>) -> FakeCloud {
        FakeCloud {
            signed_in: true,
            answer: Mutex::new(Some(answer)),
            asked: Mutex::default(),
        }
    }
}

impl CloudAccess for FakeCloud {
    fn account(&self) -> Option<CloudAccount> {
        self.signed_in.then(|| CloudAccount {
            site_url: "https://cloud.invalid".into(),
            workspace_id: WORKSPACE.into(),
            user_id: Some("user-synthetic".into()),
        })
    }

    fn agent_owner(&self) -> Option<AgentOwner> {
        None
    }

    fn request(
        &self,
        method: &'static str,
        path: String,
        _body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        self.asked.lock().unwrap().push(format!("{method} {path}"));
        let answer = self.answer.lock().unwrap().take();
        Box::pin(async move { answer.unwrap_or(Err(CloudError::Unreachable)) })
    }
}

/// A page with a transcript and the session's details, and every field a
/// generation or publication state might wrongly be read from.
fn events(session_id: &str, content: &str) -> Value {
    json!({
        "sessionId": session_id,
        "nextCursor": "cur-SECRET",
        "transcriptStatus": "complete",
        "summaryUpdatedAt": "2026-12-01T10:05:00Z",
        "session": {
            "id": session_id, "title": "TITLE-SECRET", "owner": "OWNER-SECRET",
            "project": "PROJECT-SECRET", "repo": "REPO-SECRET",
            "branch": "BRANCH-SECRET", "machine": "MACHINE-SECRET"
        },
        "events": [
            {"eventId": "evt-SECRET", "sessionId": session_id, "type": "user",
             "actorRole": "user", "content": content, "ts": "2026-12-01T10:00:00Z"}
        ]
    })
}

fn status(status: u16, message: &str) -> Result<Value, CloudError> {
    Err(CloudError::Status {
        status,
        message: Some(message.into()),
    })
}

/// Each case Cloud may answer, and what the assistant is told of it.
fn cases() -> Vec<(&'static str, Result<Value, CloudError>, CloudAnswer)> {
    let foreign_event = {
        let mut page = events(SESSION, "TRANSCRIPT-SECRET");
        page["events"][0]["sessionId"] = json!("sess-other-synthetic");
        page
    };
    let mut unnamed = events(SESSION, "TRANSCRIPT-SECRET");
    unnamed.as_object_mut().unwrap().remove("sessionId");
    vec![
        (
            "content",
            Ok(events(SESSION, "TRANSCRIPT-SECRET fix the deploy")),
            CloudAnswer::Events,
        ),
        (
            "empty",
            Ok(json!({"sessionId": SESSION, "events": [], "nextCursor": null})),
            CloudAnswer::Empty,
        ),
        (
            "403 workspace mismatch",
            status(403, "workspace_mismatch"),
            CloudAnswer::Refused,
        ),
        (
            "sign-in refused",
            Err(CloudError::Rejected),
            CloudAnswer::Refused,
        ),
        (
            "gate-only",
            Err(CloudError::GateOnly {
                relaygate_url: None,
            }),
            CloudAnswer::Refused,
        ),
        (
            "isError",
            Ok(json!({"isError": true, "content": [{"type": "text", "text": "Sanitized error."}]})),
            CloudAnswer::Unavailable,
        ),
        (
            "sanitized error body",
            Ok(json!({"error": {"code": "internal", "message": "Sanitized."}})),
            CloudAnswer::Unavailable,
        ),
        (
            "attestation unavailable",
            status(409, "attestation_unavailable"),
            CloudAnswer::Unavailable,
        ),
        (
            "403 attestation unavailable",
            status(403, "app_attestation_unavailable"),
            CloudAnswer::Unavailable,
        ),
        ("404", status(404, "Not found."), CloudAnswer::Unavailable),
        (
            "500",
            Err(CloudError::Status {
                status: 500,
                message: None,
            }),
            CloudAnswer::Unavailable,
        ),
        (
            "unreachable",
            Err(CloudError::Unreachable),
            CloudAnswer::Unavailable,
        ),
        (
            "wrong session id",
            Ok(events("sess-other-synthetic", "OTHER-TRANSCRIPT")),
            CloudAnswer::Unavailable,
        ),
        (
            "an event of another session",
            Ok(foreign_event),
            CloudAnswer::Unavailable,
        ),
        ("no session id", Ok(unnamed), CloudAnswer::Unavailable),
        (
            "no events",
            Ok(json!({"sessionId": SESSION})),
            CloudAnswer::Unavailable,
        ),
    ]
}

/// The page Skip is asked about, holding nothing of the session.
fn turns() -> Vec<(String, String)> {
    vec![(
        "user".into(),
        "Page: Sessions\n---\nOne uploaded session.\n---".into(),
    )]
}

fn assert_nothing_of_the_session(case: &str, told: &str) {
    for secret in SECRETS {
        assert!(
            !told.contains(secret),
            "{case}: {secret} reached the assistant"
        );
    }
}

#[tokio::test]
async fn every_answer_withholds_the_session_and_leaves_its_facts_unknown() {
    for (case, answer, expected) in cases() {
        let cloud = FakeCloud::answering(answer);
        let context = assistant_context(&cloud, SESSION).await;
        assert_eq!(context, CloudSessionContext::unknown(expected), "{case}");
        assert_eq!(
            *cloud.asked.lock().unwrap(),
            [format!(
                "GET /workspaces/{WORKSPACE}/reflex/sessions/{SESSION}/events?order=desc&limit=200"
            )],
            "{case}"
        );
        let told = prompt(&with_cloud(&turns(), &context));
        assert_nothing_of_the_session(case, &told);
        assert!(told.contains(CLOUD_WITHHELD), "{case}");
        assert!(
            told.contains("Upload generation: unknown. Publication: unknown."),
            "{case}"
        );
        let said = match expected {
            CloudAnswer::Events => "Cloud session context: withheld",
            CloudAnswer::Empty => "Cloud session context: none returned",
            CloudAnswer::Refused => "Cloud session context: refused",
            CloudAnswer::Unavailable => "Cloud session context: unavailable",
        };
        assert!(told.contains(said), "{case}: {told}");
    }
}

#[tokio::test]
async fn signed_out_asks_nothing_and_is_unavailable() {
    let cloud = FakeCloud {
        signed_in: false,
        ..FakeCloud::answering(Ok(events(SESSION, "TRANSCRIPT-SECRET")))
    };
    let context = assistant_context(&cloud, SESSION).await;
    assert_eq!(
        context,
        CloudSessionContext::unknown(CloudAnswer::Unavailable)
    );
    assert!(cloud.asked.lock().unwrap().is_empty());
}

#[test]
fn one_known_fact_still_withholds_the_session() {
    let context = CloudSessionContext {
        answer: CloudAnswer::Events,
        generation: Fact::Known(Generation::Current),
        visibility: Fact::Unknown,
    };
    let told = prompt(&with_cloud(&turns(), &context));
    assert!(told.contains("Upload generation: known. Publication: unknown."));
    assert!(told.contains(CLOUD_WITHHELD));
    let hidden = CloudSessionContext {
        visibility: Fact::Known(Visibility::Hidden),
        generation: Fact::Unknown,
        ..context
    };
    assert!(prompt(&with_cloud(&turns(), &hidden)).contains("Upload generation: unknown."));
}

#[cfg(all(test, unix))]
mod run_tests;
