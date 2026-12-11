use super::*;

fn human(turns: &mut Turns, text: &str, key: &str) -> Admission {
    turns.admit(Origin::Human, text.into(), Some(key)).unwrap()
}
fn start(admission: Admission) -> Prompt {
    match admission {
        Admission::Start(p) => p,
        other => panic!("expected start, got {other:?}"),
    }
}

#[test]
fn repeated_idle_relay_turns_need_no_human_prompt() {
    let mut t = Turns::default();
    for n in 0..3 {
        assert_eq!(t.foreground(), Foreground::Idle);
        let p = start(
            t.admit(
                Origin::Relay(format!("mail-{n}")),
                "peer text".into(),
                Some(&format!("key-{n}")),
            )
            .unwrap(),
        );
        assert_eq!(t.foreground(), Foreground::Running);
        assert_eq!(t.finish(p.serial).unwrap().next, None);
    }
}

#[test]
fn human_prompts_queue_in_order_and_prevent_another_peer_turn() {
    let mut t = Turns::default();
    let p = start(
        t.admit(
            Origin::Relay("mail".into()),
            "peer".into(),
            Some("relay-key"),
        )
        .unwrap(),
    );
    assert_eq!(human(&mut t, "first human", "h1"), Admission::Queued(2));
    assert_eq!(human(&mut t, "second human", "h2"), Admission::Queued(3));
    assert_eq!(
        t.admit(Origin::Relay("other".into()), "peer".into(), None),
        Err(Refusal::Busy)
    );
    let next = t.finish(p.serial).unwrap().next.unwrap();
    assert_eq!(next.text, "first human");
    let next = t.finish(next.serial).unwrap().next.unwrap();
    assert_eq!(next.text, "second human");
    assert!(t.finish(next.serial).unwrap().next.is_none());
}

#[test]
fn multiple_permission_requests_never_implicitly_approve_each_other() {
    let mut t = Turns::default();
    let p = start(human(&mut t, "human", "h"));
    t.decision(p.serial, "read-1").unwrap();
    t.decision(p.serial, "write-2").unwrap();
    assert_eq!(t.foreground(), Foreground::RequiresAction);
    t.answer("read-1").unwrap();
    assert_eq!(t.foreground(), Foreground::RequiresAction);
    t.answer("write-2").unwrap();
    assert_eq!(t.foreground(), Foreground::Running);
    assert_eq!(t.answer("write-2"), Err(Refusal::Stale));
}

#[test]
fn stop_discards_no_work_without_returning_its_explicit_cancellation() {
    let mut t = Turns::default();
    let p = start(human(&mut t, "one", "one"));
    human(&mut t, "queued", "two");
    t.decision(p.serial, "permission").unwrap();
    let cancelled = t.cancel();
    assert_eq!(cancelled.active, Some(p.serial));
    assert_eq!(cancelled.queued.len(), 1);
    assert_eq!(cancelled.queued[0].text, "queued");
    assert_eq!(cancelled.decisions, vec!["permission"]);
    assert_eq!(t.foreground(), Foreground::Cancelling);
    assert_eq!(t.answer("permission"), Err(Refusal::Stale));
    assert_eq!(human(&mut t, "queued", "two"), Admission::Existing(2));
    assert!(t.finish(p.serial).unwrap().next.is_none());
    assert_eq!(t.foreground(), Foreground::Idle);
}

#[test]
fn a_new_human_prompt_after_stop_waits_for_the_exact_child_cancellation() {
    let mut t = Turns::default();
    let p = start(human(&mut t, "one", "one"));
    t.cancel();
    assert_eq!(human(&mut t, "after stop", "two"), Admission::Queued(2));
    assert_eq!(t.finish(p.serial + 10), Err(Refusal::Stale));
    assert_eq!(t.foreground(), Foreground::Cancelling);
    let next = t.finish(p.serial).unwrap().next.unwrap();
    assert_eq!(next.text, "after stop");
    assert_eq!(t.foreground(), Foreground::Running);
    assert_eq!(t.finish(p.serial), Err(Refusal::Stale));
    assert_eq!(t.active(), Some(&next));
}

#[test]
fn idempotency_is_scoped_to_exact_source_and_content_even_after_completion() {
    let mut t = Turns::default();
    let p = start(human(&mut t, "hello", "same"));
    t.finish(p.serial).unwrap();
    assert_eq!(
        human(&mut t, "hello", "same"),
        Admission::Existing(p.serial)
    );
    assert_eq!(
        t.admit(Origin::Human, "changed".into(), Some("same")),
        Err(Refusal::KeyReused)
    );
    assert_eq!(
        t.admit(Origin::Relay("peer".into()), "hello".into(), Some("same")),
        Err(Refusal::KeyReused)
    );
}

#[test]
fn full_queue_leaves_relay_unclaimed_and_human_retry_unrecorded() {
    let mut t = Turns::default();
    start(human(&mut t, "active", "active"));
    for n in 0..MAX_WAITING {
        human(&mut t, "queued", &format!("{n}"));
    }
    assert_eq!(
        t.admit(Origin::Human, "full".into(), Some("retry")),
        Err(Refusal::Full)
    );
    assert!(!t.keys.contains_key("retry"));
    assert_eq!(
        t.admit(Origin::Relay("peer".into()), "peer".into(), Some("peer")),
        Err(Refusal::Busy)
    );
    assert!(!t.keys.contains_key("peer"));
}

#[test]
fn session_limit_does_not_evict_old_idempotency_keys() {
    let mut t = Turns::default();
    for n in 0..MAX_PROMPTS {
        let p = start(human(&mut t, "hello", &format!("{n}")));
        t.finish(p.serial).unwrap();
    }
    assert_eq!(human(&mut t, "hello", "0"), Admission::Existing(1));
    assert_eq!(
        t.admit(Origin::Human, "new".into(), Some("new")),
        Err(Refusal::Full)
    );
    // The deliberate keyed retry cap does not retire an otherwise healthy
    // conversation or consume automatic delivery capacity.
    let unkeyed = start(t.admit(Origin::Human, "new unkeyed".into(), None).unwrap());
    t.finish(unkeyed.serial).unwrap();
    let peer = start(
        t.admit(Origin::Relay("mail".into()), "peer".into(), None)
            .unwrap(),
    );
    t.finish(peer.serial).unwrap();
}

#[test]
fn disconnect_is_terminal_and_retains_the_active_unknown_outcome() {
    let mut t = Turns::default();
    let p = start(
        t.admit(Origin::Relay("mail".into()), "peer".into(), Some("r"))
            .unwrap(),
    );
    let cancellation = t.disconnected();
    assert_eq!(cancellation.active, Some(p.serial));
    assert_eq!(t.active(), Some(&p));
    assert_eq!(t.foreground(), Foreground::Closed);
    assert_eq!(
        t.admit(Origin::Human, "new".into(), None),
        Err(Refusal::Closed)
    );
    assert!(t.finish(p.serial).unwrap().next.is_none());
    assert_eq!(t.foreground(), Foreground::Closed);
}

#[test]
fn invalid_input_never_takes_a_slot_or_idempotency_key() {
    let mut t = Turns::default();
    for (text, key) in [
        ("".into(), "a".into()),
        ("ok".into(), "".into()),
        ("ok".into(), "a".repeat(256)),
        ("x".repeat(MAX_TEXT + 1), "large".into()),
    ] {
        assert_eq!(
            t.admit(Origin::Human, text, Some(&key)),
            Err(Refusal::Invalid)
        );
    }
    assert_eq!(start(human(&mut t, "valid", "a")).serial, 1);
}

#[test]
fn retained_idempotency_content_has_a_session_byte_budget() {
    let mut t = Turns::default();
    for n in 0..MAX_RETAINED / MAX_TEXT {
        let p = start(
            t.admit(Origin::Human, "x".repeat(MAX_TEXT), Some(&format!("{n}")))
                .unwrap(),
        );
        t.finish(p.serial).unwrap();
    }
    assert_eq!(
        t.admit(Origin::Human, "more".into(), Some("more")),
        Err(Refusal::Full)
    );
    assert_eq!(
        t.admit(Origin::Human, "x".repeat(MAX_TEXT), Some("0")),
        Ok(Admission::Existing(1))
    );
}

#[test]
fn unkeyed_and_relay_turns_do_not_exhaust_lifetime_budgets() {
    let mut t = Turns::default();
    for n in 0..1024 {
        let p = start(t.admit(Origin::Human, "x".repeat(16384), None).unwrap());
        t.finish(p.serial).unwrap();
        let p = start(
            t.admit(Origin::Relay(format!("m-{n}")), "peer".into(), None)
                .unwrap(),
        );
        t.finish(p.serial).unwrap();
    }
    assert!(t.keys.is_empty());
    assert_eq!(t.retained_bytes, 0);
    assert_eq!(t.active_bytes, 0);
}

#[test]
fn cancel_releases_queued_resource_budget() {
    let mut t = Turns::default();
    let p = start(t.admit(Origin::Human, "x".into(), None).unwrap());
    t.admit(Origin::Human, "y".repeat(MAX_TEXT), None).unwrap();
    t.cancel();
    assert_eq!(t.active_bytes, 1);
    t.finish(p.serial).unwrap();
    assert_eq!(t.active_bytes, 0);
}
