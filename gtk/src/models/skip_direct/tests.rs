//! The Mac's `SkipDirectTests` pin the same rules.

use super::*;

const MAC_SKIP_DIRECT: &str =
    include_str!("../../../../macos/Sources/RelayDesktopCore/SkipDirect.swift");

fn message(id: &str, mine: bool, text: &str) -> DirectMessage {
    serde_json::from_value(serde_json::json!({
        "id": id, "mine": mine, "sender": if mine { "ada" } else { "skip" }, "text": text,
    }))
    .unwrap()
}

fn read(owner: &str, messages: Vec<DirectMessage>) -> SkipDirectData {
    let mut data = SkipDirectData::default();
    data.follow(owner);
    data.read(owner, Ok(messages));
    data
}

#[test]
fn only_a_refusal_as_made_is_certainly_unsent_as_on_the_mac() {
    for kind in [
        "invalid_params",
        "not_found",
        "refused",
        "relaycast_refused",
        "unauthorized",
        "not_signed_in",
    ] {
        assert!(skip_direct_never_sent(kind), "{kind}");
    }
    for kind in [
        "relaycast_unreachable",
        "internal",
        "core_unreachable",
        "shutting_down",
        "cloud_failed",
        "",
    ] {
        assert!(!skip_direct_never_sent(kind), "{kind}");
    }
    for kind in [
        "parse_error",
        "invalid_request",
        "method_not_found",
        "invalid_params",
        "bridge_version_mismatch",
        "rate_limited",
        "handshake_required",
        "not_signed_in",
        "refused",
        "relaycast_refused",
        "unauthorized",
        "plan_limit_exceeded",
        "not_found",
        "conflict",
    ] {
        assert!(skip_direct_never_sent(kind));
        assert!(MAC_SKIP_DIRECT.contains(&format!("\"{kind}\"")), "{kind}");
    }
    assert!(MAC_SKIP_DIRECT.contains(&format!("endpoint = \"{SKIP_DIRECT_ENDPOINT}\"")));
}

#[test]
fn a_send_shows_until_the_relay_lists_its_id() {
    let earlier = vec![message("1", true, "hello"), message("2", false, "Hi.")];
    let mut data = SkipDirectData::default();
    data.follow("o");
    assert_eq!(data.begin("hello"), None, "not before the history is read");
    data.read("o", Ok(earlier.clone()));
    assert_eq!(data.begin("  "), None, "nothing to send");
    let token = data.begin(" hello ").unwrap();
    assert_eq!(data.begin("again"), None, "one send at a time");
    let last = data.lines().pop().unwrap();
    assert_eq!(
        (last.text.as_str(), last.state, last.token),
        ("hello", SkipDirectState::Sending, Some(token))
    );

    assert_eq!(
        data.answered(token, "o", SkipSendOutcome::Sent(Some("3".into()))),
        None
    );
    assert_eq!(data.lines().pop().unwrap().state, SkipDirectState::Sent);
    let mut other = earlier.clone();
    other.push(message("4", true, "hello"));
    data.read("o", Ok(other));
    assert_eq!(data.outgoing.len(), 1, "only its own id settles it");
    let mut now = earlier;
    now.push(message("3", true, "hello"));
    data.read("o", Ok(now));
    assert!(data.outgoing.is_empty());
    assert!(data.awaiting_reply());

    let unnumbered = data.begin("no id").unwrap();
    assert_eq!(
        data.answered(unnumbered, "o", SkipSendOutcome::Sent(None)),
        None
    );
    assert!(
        data.outgoing.is_empty(),
        "taken without an id: its history shows it"
    );
}

#[test]
fn a_refused_send_goes_back_and_a_lost_one_stays_until_the_person_decides() {
    let mut data = read("o", vec![]);
    let token = data.begin("status?").unwrap();
    assert_eq!(
        data.answered(token, "o", SkipSendOutcome::Rejected)
            .as_deref(),
        Some("status?")
    );
    assert!(data.outgoing.is_empty());

    let lost = data.begin("status?").unwrap();
    assert_eq!(data.answered(lost, "o", SkipSendOutcome::Unknown), None);
    assert_eq!(
        data.lines().pop().unwrap().state,
        SkipDirectState::Unconfirmed
    );
    // The same words sent from another device are another message: a read
    // never settles a lost send.
    data.read(
        "o",
        Ok(vec![
            message("1", true, "status?"),
            message("2", true, "status?"),
        ]),
    );
    assert_eq!(
        data.lines().pop().unwrap().state,
        SkipDirectState::Unconfirmed
    );
    assert_eq!(data.retract(lost + 1), None);
    assert_eq!(
        data.retract(lost).as_deref(),
        Some("status?"),
        "only the person settles it"
    );
    assert!(data.outgoing.is_empty());
}

#[test]
fn two_lost_sends_of_the_same_words_stay_apart() {
    let mut data = read("o", vec![]);
    let first = data.begin("deploy").unwrap();
    data.answered(first, "o", SkipSendOutcome::Unknown);
    let second = data.begin("deploy").unwrap();
    data.answered(second, "o", SkipSendOutcome::Unknown);
    data.read("o", Ok(vec![message("7", true, "deploy")]));
    let tokens: Vec<u64> = data.outgoing.iter().map(|send| send.token).collect();
    assert_eq!(tokens, [first, second]);
    assert_eq!(data.retract(second).as_deref(), Some("deploy"));
    assert_eq!(data.outgoing.len(), 1);
}

#[test]
fn another_owner_starts_empty_and_drops_the_old_answers() {
    let mut data = read("site|ada|ws", vec![message("1", false, "Morning.")]);
    let token = data.begin("mine").unwrap();
    assert!(data.follow("site|bob|ws"));
    assert!(!data.follow("site|bob|ws"));
    assert!(data.messages.is_none() && data.outgoing.is_empty());
    assert_eq!(
        data.answered(token, "site|ada|ws", SkipSendOutcome::Rejected),
        None
    );
    data.read("site|ada|ws", Ok(vec![message("9", false, "ada's")]));
    assert!(
        data.messages.is_none(),
        "ada's conversation never shows for bob"
    );
}

#[test]
fn skips_newest_reply_is_marked_read_once() {
    let mut data = read(
        "o",
        vec![
            message("9", false, "a"),
            message("10", false, "b"),
            message("11", true, "c"),
        ],
    );
    assert_eq!(data.unmarked_newest().as_deref(), Some("10"));
    data.marked_read = Some("10".into());
    assert_eq!(data.unmarked_newest(), None);
}

#[test]
fn text_put_back_keeps_what_was_typed() {
    assert_eq!(skip_direct_restored("Lost", ""), "Lost");
    assert_eq!(skip_direct_restored("Lost", "  "), "Lost");
    assert_eq!(
        skip_direct_restored("Lost", "typed since"),
        "Lost typed since"
    );
    assert!(MAC_SKIP_DIRECT.contains("\\(text) \\(kept)"));
}

#[test]
fn skips_replies_are_marked_read_only_when_seen_and_only_as_the_owner() {
    assert!(skip_direct_marks_read(true, true, true));
    assert!(
        !skip_direct_marks_read(false, true, true),
        "a window not in front"
    );
    assert!(!skip_direct_marks_read(true, false, true), "another page");
    assert!(
        !skip_direct_marks_read(true, true, false),
        "a core that does not mark"
    );
    let owner = MessagingOwner {
        site_url: "https://agentrelay.example".into(),
        workspace_id: "ws".into(),
        user_id: "ada".into(),
    };
    let mut data = read(
        "o",
        vec![message("9", false, "a"), message("10", false, "b")],
    );
    let params = data.mark_read(owner.clone()).unwrap();
    assert_eq!(params.message_id, "10");
    assert_eq!(params.expect, Some(owner.clone()));
    assert!(data.mark_read(owner).is_none(), "marked once");
}

/// A, then B, then A again: an answer to A's send from before settles
/// nothing A sent since, whether it was taken or refused.
#[test]
fn a_late_answer_from_an_earlier_session_settles_nothing_sent_since() {
    let mut data = read("site|ada|ws", vec![]);
    let old = data.begin("before the switch").unwrap();
    data.follow("site|bob|ws");
    data.follow("site|ada|ws");
    data.read("site|ada|ws", Ok(vec![]));
    let new = data.begin("after the switch").unwrap();
    assert_ne!(old, new, "tokens are never reused");
    assert_eq!(
        data.answered(old, "site|ada|ws", SkipSendOutcome::Rejected),
        None
    );
    data.answered(old, "site|ada|ws", SkipSendOutcome::Sent(Some("9".into())));
    assert_eq!(data.outgoing.len(), 1);
    assert_eq!(data.outgoing[0].token, new);
    assert_eq!(data.outgoing[0].state, SkipDirectState::Sending);
}
