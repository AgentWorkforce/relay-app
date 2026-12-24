//! Reading a question's choices and source, and what answering with them
//! sends.

use super::actions::answer_body;
use super::client::{listing, MAX_CHOICES};
use crate::contract::owner_inbox::{OwnerInboxKind, OwnerInboxSeverity, OwnerInboxSource};
use agent_relay_node::relay::protocol::ErrorKind;
use serde_json::{json, Value};

const Q: &str = "huq_0123456789ab";
const P: &str = "apq_0123456789ab";

fn question(extra: Value) -> Value {
    let mut row = json!({
        "kind": "question",
        "request_id": Q,
        "status": "pending",
        "severity": "urgent",
        "requester": { "agent_id": "agt_builder", "name": "builder" },
        "question": "Ship it?",
        "created_at": "2026-12-21T10:00:00Z",
    });
    for (key, value) in extra.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn one(row: Value) -> crate::contract::owner_inbox::OwnerInboxItem {
    let listed = listing(&json!({ "items": [row] })).unwrap();
    assert_eq!(listed.items.len(), 1, "the card is kept");
    listed.items.into_iter().next().unwrap()
}

fn yes_no() -> Value {
    json!([{ "id": "yes", "label": "Yes" }, { "id": "no", "label": "No" }])
}

#[test]
fn a_question_without_the_new_fields_reads_as_before() {
    let item = one(question(json!({})));
    assert_eq!(item.kind, OwnerInboxKind::Question);
    assert_eq!(item.severity, OwnerInboxSeverity::Urgent);
    assert!(item.choices.is_empty());
    assert!(!item.multi_select);
    assert!(!item.allow_other);
    assert_eq!(item.source, None);
}

#[test]
fn choices_keep_their_order_labels_and_descriptions() {
    let item = one(question(json!({
        "choices": [
            { "id": "b", "label": "  Second  ", "description": "Slower, safer" },
            { "id": "a-1", "label": "First", "description": "  " },
            { "id": "c_2", "label": "Third", "future": true },
        ],
        "multi_select": true,
        "allow_other": true,
    })));
    let ids: Vec<&str> = item.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["b", "a-1", "c_2"]);
    assert_eq!(item.choices[0].label, "Second");
    assert_eq!(
        item.choices[0].description.as_deref(),
        Some("Slower, safer")
    );
    assert_eq!(item.choices[1].description, None);
    assert!(item.multi_select);
    assert!(item.allow_other);
}

#[test]
fn malformed_choices_keep_the_card_but_take_no_answer() {
    let many: Vec<Value> = (0..=MAX_CHOICES)
        .map(|n| json!({ "id": format!("c{n}"), "label": format!("C{n}") }))
        .collect();
    for choices in [
        json!("yes,no"),
        json!({ "id": "yes" }),
        json!([{ "id": "yes", "label": "Yes" }]),
        json!(many),
        json!([{ "id": "yes", "label": "Yes" }, { "id": "yes", "label": "Also yes" }]),
        json!([{ "id": "yes", "label": "Yes" }, { "id": "n o", "label": "No" }]),
        json!([{ "id": "yes", "label": "Yes" }, { "id": "no", "label": "" }]),
        json!([{ "id": "yes", "label": "Yes" }, { "id": "no" }]),
        json!([{ "id": "yes", "label": "Yes" }, { "id": 2, "label": "No" }]),
        json!([{ "id": "yes", "label": "Yes" }, "no"]),
        json!([{ "id": "x".repeat(65), "label": "Long" }, { "id": "no", "label": "No" }]),
    ] {
        let item = one(question(
            json!({ "choices": choices, "multi_select": true, "allow_other": true }),
        ));
        assert!(item.choices.is_empty() && item.choices_unreadable, "{choices}");
        // Neither means anything without choices to read.
        assert!(!item.multi_select && !item.allow_other);
        refused(answer_body(&item, Some("yes"), &[]));
        refused(answer_body(&item, None, &ids(&["yes"])));
    }
}

#[test]
fn a_question_that_offers_no_choices_is_answered_in_words() {
    for choices in [Value::Null, json!([])] {
        let item = one(question(json!({ "choices": choices, "multi_select": true })));
        assert!(item.choices.is_empty() && !item.choices_unreadable);
        assert!(!item.multi_select);
        assert_eq!(
            answer_body(&item, Some("later"), &[]).unwrap(),
            json!({ "answer": "later" })
        );
    }
}

#[test]
fn strange_flags_and_severities_never_drop_a_card() {
    let item = one(question(json!({
        "choices": yes_no(),
        "multi_select": "yes",
        "allow_other": 1,
        "severity": "catastrophic",
        "source": "codex",
    })));
    assert!(!item.multi_select);
    assert!(!item.allow_other);
    assert_eq!(item.severity, OwnerInboxSeverity::Normal);
    assert_eq!(item.source, None);
    assert_eq!(item.choices.len(), 2);
}

#[test]
fn bidi_controls_are_written_out_in_choices_and_the_source() {
    let item = one(question(json!({
        "choices": [
            { "id": "yes", "label": "Keep \u{202E}eteleD", "description": "\u{2066}Safe\u{2069}" },
            { "id": "no", "label": "العربية" },
        ],
        "source": { "harness": "codex\u{200F}", "cwd_label": "\u{061C}app" },
    })));
    assert_eq!(item.choices[0].label, "Keep \\u{202E}eteleD");
    assert_eq!(
        item.choices[0].description.as_deref(),
        Some("\\u{2066}Safe\\u{2069}")
    );
    // Right-to-left text itself stays as it is.
    assert_eq!(item.choices[1].label, "العربية");
    let source = item.source.unwrap();
    assert_eq!(source.harness.as_deref(), Some("codex\\u{200F}"));
    assert_eq!(source.cwd_label.as_deref(), Some("\\u{061C}app"));
}

#[test]
fn bidi_controls_are_written_out_in_the_question_and_the_note() {
    let item = one(question(json!({ "question": "Keep \u{202E}eteled\nor \u{2066}not\u{2069}?" })));
    // Its lines stay lines.
    assert_eq!(
        item.question.as_deref(),
        Some("Keep \\u{202E}eteled\nor \\u{2066}not\\u{2069}?")
    );
    let item = one(json!({
        "kind": "approval",
        "request_id": P,
        "status": "pending",
        "actions": [{ "class": "deploy", "target": "prod" }],
        "note": "Safe \u{202E}ton\u{200F}",
        "created_at": "2026-12-21T10:00:00Z",
    }));
    assert_eq!(item.note.as_deref(), Some("Safe \\u{202E}ton\\u{200F}"));
}

#[test]
fn source_parts_are_optional_and_one_line() {
    let item = one(question(json!({
        "source": { "harness": "codex", "session_id": "019b-abc", "tool": null, "cwd_label": "relay\napp", "extra": 1 },
    })));
    assert_eq!(
        item.source,
        Some(OwnerInboxSource {
            harness: Some("codex".into()),
            session_id: Some("019b-abc".into()),
            tool: None,
            cwd_label: Some("relay app".into()),
        })
    );
    let item = one(question(json!({ "source": { "harness": "  " } })));
    assert_eq!(item.source, None);
}

#[test]
fn approvals_take_no_choices_or_source() {
    let item = one(json!({
        "kind": "approval",
        "request_id": P,
        "status": "pending",
        "severity": "normal",
        "actions": [{ "class": "deploy", "target": "prod" }],
        "choices": yes_no(),
        "allow_other": true,
        "source": { "harness": "codex" },
        "created_at": "2026-12-21T10:00:00Z",
    }));
    assert!(item.choices.is_empty());
    assert!(!item.allow_other);
    assert_eq!(item.source, None);
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| id.to_string()).collect()
}

fn refused(result: Result<Value, agent_relay_node::relay::protocol::RpcError>) {
    assert_eq!(result.unwrap_err().data.kind, ErrorKind::InvalidParams);
}

#[test]
fn a_question_without_choices_sends_its_answer_only() {
    let item = one(question(json!({})));
    assert_eq!(
        answer_body(&item, Some("later"), &[]).unwrap(),
        json!({ "answer": "later" })
    );
    refused(answer_body(&item, None, &[]));
    refused(answer_body(&item, Some("yes"), &ids(&["yes"])));
}

#[test]
fn a_single_choice_sends_its_id() {
    let item = one(question(json!({ "choices": yes_no() })));
    assert_eq!(
        answer_body(&item, None, &ids(&["no"])).unwrap(),
        json!({ "choice_ids": ["no"] })
    );
    // Picking the same choice twice is one pick.
    assert_eq!(
        answer_body(&item, None, &ids(&["yes", "yes"])).unwrap(),
        json!({ "choice_ids": ["yes"] })
    );
    refused(answer_body(&item, None, &ids(&["yes", "no"])));
    refused(answer_body(&item, None, &ids(&["maybe"])));
    refused(answer_body(&item, None, &[]));
    // Words only when the agent allows another answer.
    refused(answer_body(&item, Some("maybe"), &[]));
    refused(answer_body(&item, Some("maybe"), &ids(&["yes"])));
}

#[test]
fn several_choices_go_in_the_agents_order() {
    let item = one(question(json!({
        "choices": [
            { "id": "lint", "label": "Lint" },
            { "id": "test", "label": "Test" },
            { "id": "docs", "label": "Docs" },
        ],
        "multi_select": true,
    })));
    assert_eq!(
        answer_body(&item, None, &ids(&["docs", "lint"])).unwrap(),
        json!({ "choice_ids": ["lint", "docs"] })
    );
    refused(answer_body(&item, None, &ids(&["lint", "deploy"])));
}

#[test]
fn another_answer_goes_alone_or_beside_several_choices() {
    let item = one(question(json!({
        "choices": [{ "id": "a", "label": "A" }, { "id": "b", "label": "B" }],
        "multi_select": true,
        "allow_other": true,
    })));
    assert_eq!(
        answer_body(&item, Some("C instead"), &[]).unwrap(),
        json!({ "answer": "C instead" })
    );
    // A multi-select question that allows another answer takes both, as
    // Control's resolveSelection does, the choices in the agent's order.
    assert_eq!(
        answer_body(&item, Some("and C"), &ids(&["b", "a"])).unwrap(),
        json!({ "choice_ids": ["a", "b"], "answer": "and C" })
    );
    refused(answer_body(&item, None, &[]));
}

#[test]
fn a_single_choice_question_takes_a_choice_or_words_never_both() {
    let item = one(question(json!({
        "choices": [{ "id": "a", "label": "A" }, { "id": "b", "label": "B" }],
        "allow_other": true,
    })));
    assert_eq!(
        answer_body(&item, Some("C instead"), &[]).unwrap(),
        json!({ "answer": "C instead" })
    );
    refused(answer_body(&item, Some("and C"), &ids(&["a"])));
}

/// Beta.14 sent `{"answer":"yes"}` to a yes/no question and the site refused
/// it ("Pick one of this question's choice_ids"). A listed yes/no question
/// now keeps its choices, and an answer in words alone is refused here
/// before it reaches the site.
#[test]
fn a_yes_no_question_never_sends_yes_as_words() {
    let item = one(question(json!({
        "choices": [
            { "id": "yes", "label": "Yes", "description": "Ship it" },
            { "id": "no", "label": "No" },
        ],
    })));
    assert_eq!(item.choices.len(), 2);
    assert_eq!(item.choices[0].description.as_deref(), Some("Ship it"));
    refused(answer_body(&item, Some("yes"), &[]));
    assert_eq!(
        answer_body(&item, None, &ids(&["yes"])).unwrap(),
        json!({ "choice_ids": ["yes"] })
    );
}
