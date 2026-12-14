use super::*;
use agent_relay_desktop_core::contract::owner_inbox::OwnerInboxSeverity;

fn item(id: &str, kind: OwnerInboxKind, severity: OwnerInboxSeverity, at: &str) -> OwnerInboxItem {
    OwnerInboxItem {
        kind,
        request_id: id.into(),
        severity,
        requester_name: Some("builder".into()),
        requester_agent_id: None,
        question: (kind == OwnerInboxKind::Question).then(|| "Synthetic question?".into()),
        actions: Vec::new(),
        note: None,
        single_use: None,
        created_at: at.into(),
        expires_at: None,
        alerted: false,
    }
}

#[test]
fn local_request_date_and_time_for_both_kinds() {
    let zone = super::super::time::tests::zone();
    for (kind, at) in [
        (OwnerInboxKind::Question, "2026-12-31T23:09:00.100Z"),
        (OwnerInboxKind::Approval, "2027-01-01T02:09:00+03:00"),
    ] {
        let request = item("request", kind, OwnerInboxSeverity::Normal, at);
        assert_eq!(
            owner_inbox_requested_at(&request, &zone).as_deref(),
            Some("Jan 1 2027, 01:09")
        );
    }
    let invalid = item(
        "invalid",
        OwnerInboxKind::Approval,
        OwnerInboxSeverity::Normal,
        "invalid",
    );
    assert_eq!(owner_inbox_requested_at(&invalid, &zone), None);
}

fn state(items: Vec<OwnerInboxItem>, revision: u64) -> OwnerInboxState {
    OwnerInboxState {
        signed_in: true,
        count: items.len() as u32,
        items,
        truncated: false,
        revision,
        status: "ready".into(),
        notification_status: "ready".into(),
        withdrawn: Vec::new(),
    }
}

fn error(kind: ErrorKind, message: &str) -> CoreError {
    CoreError {
        failure: Failure::Core(kind),
        message: message.into(),
        retryable: false,
        plan_limit: None,
    }
}

const Q_OLD: &str = "huq_normalold01";
const Q_NEW: &str = "huq_blocking001";
const P_URGENT: &str = "apq_urgent00001";

fn mixed() -> Vec<OwnerInboxItem> {
    use OwnerInboxKind::*;
    use OwnerInboxSeverity::*;
    vec![
        item(Q_OLD, Question, Normal, "2026-12-01T00:00:00Z"),
        item(P_URGENT, Approval, Urgent, "2026-12-01T00:00:02Z"),
        item(Q_NEW, Question, Blocking, "2026-12-01T00:00:05Z"),
    ]
}

fn ids(data: &OwnerInboxData) -> Vec<&str> {
    data.shown()
        .iter()
        .map(|item| item.request_id.as_str())
        .collect()
}

#[test]
fn most_severe_first_then_oldest_and_the_filter_picks_a_kind() {
    let mut data = OwnerInboxData::default();
    assert!(data.apply(state(mixed(), 1)));
    assert_eq!(data.count(), 3);
    assert_eq!(ids(&data), [Q_NEW, P_URGENT, Q_OLD]);
    data.filter = OwnerInboxFilter::Questions;
    assert_eq!(ids(&data), [Q_NEW, Q_OLD]);
    data.filter = OwnerInboxFilter::Approvals;
    assert_eq!(ids(&data), [P_URGENT]);
    // The same revision changes nothing.
    assert!(!data.apply(state(mixed(), 1)));
}

#[test]
fn signing_out_clears_the_list_and_count() {
    let mut data = OwnerInboxData::default();
    data.apply(state(mixed(), 1));
    data.open_item(Q_NEW);
    let mut out = state(Vec::new(), 0);
    out.signed_in = false;
    out.status = "signed_out".into();
    assert!(data.apply(out));
    assert_eq!(data.count(), 0);
    assert!(data.shown().is_empty() && data.open.is_none());
}

#[test]
fn an_older_listing_cannot_restore_a_settled_item() {
    let mut data = OwnerInboxData::default();
    data.apply(state(mixed(), 1));
    data.open_item(Q_NEW);
    let remaining: Vec<_> = mixed()
        .into_iter()
        .filter(|item| item.request_id != Q_OLD)
        .collect();
    let old_read = data.read_epoch();
    data.settle(Q_OLD);
    data.apply(state(remaining, 2));
    assert!(!data.apply_read(old_read, state(mixed(), 1)));
    assert_eq!(data.count(), 2);
    assert!(data.item(Q_OLD).is_none());
    assert_eq!(data.open.as_deref(), Some(Q_NEW));
    let current_read = data.read_epoch();
    assert!(
        data.apply_read(current_read, state(mixed(), 0)),
        "A restarted core's revision zero is accepted without clearing the owner"
    );
    assert_eq!(data.count(), 3);
}

#[test]
fn an_item_answered_elsewhere_leaves_and_closes() {
    let mut data = OwnerInboxData::default();
    data.apply(state(mixed(), 1));
    assert!(data.open_item(Q_OLD));
    let rest: Vec<_> = mixed()
        .into_iter()
        .filter(|i| i.request_id != Q_OLD)
        .collect();
    data.apply(state(rest, 2));
    assert_eq!(data.open, None);
    assert_eq!(data.count(), 2);
}

#[test]
fn conflicts_and_gone_leave_but_expired_says_so() {
    let mut data = OwnerInboxData::default();
    data.apply(state(mixed(), 1));
    let answered = error(
        ErrorKind::Conflict,
        "This question was already answered differently.",
    );
    assert_eq!(data.failed(Q_OLD, &answered), OwnerInboxOutcome::Leave);
    assert_eq!(data.notice, None);
    let gone = error(
        ErrorKind::NotFound,
        "This question is no longer waiting for you.",
    );
    assert_eq!(data.failed(P_URGENT, &gone), OwnerInboxOutcome::Leave);
    let expired = error(ErrorKind::Conflict, EXPIRED_MESSAGE);
    assert_eq!(data.failed(Q_NEW, &expired), OwnerInboxOutcome::Expired);
    assert_eq!(data.notice.as_deref(), Some(OWNER_INBOX_EXPIRED));
    assert!(data.shown().is_empty());
    assert_eq!(data.count(), 0);
    let busy = error(ErrorKind::RateLimited, "Try again in a moment.");
    assert_eq!(
        data.failed(Q_NEW, &busy),
        OwnerInboxOutcome::Failed("Try again in a moment.".into())
    );
}

#[test]
fn a_notification_opens_its_item_once_listed() {
    let link = format!("{OWNER_INBOX_LINK}{P_URGENT}");
    assert_eq!(owner_inbox_link_item(&link), Some(P_URGENT));
    for bad in [
        "https://example.com",
        "agent-relay-owner-inbox:",
        "agent-relay-owner-inbox:huq_../x",
        "agent-relay-owner-inbox:xyz_abcdefgh",
    ] {
        assert_eq!(owner_inbox_link_item(bad), None, "{bad}");
    }
    let mut data = OwnerInboxData {
        filter: OwnerInboxFilter::Questions,
        ..Default::default()
    };
    data.wanted = Some(P_URGENT.into());
    data.apply(state(mixed(), 1));
    assert_eq!(data.open.as_deref(), Some(P_URGENT));
    assert_eq!(data.filter, OwnerInboxFilter::All);
    assert_eq!(data.wanted, None);
}

#[test]
fn expiry_is_optional_and_answers_are_bounded() {
    let now = DateTime::parse_from_rfc3339("2026-12-02T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let mut held = item(
        P_URGENT,
        OwnerInboxKind::Approval,
        OwnerInboxSeverity::Urgent,
        "2026-12-01T00:00:00Z",
    );
    assert!(!owner_inbox_expired(&held, now));
    held.expires_at = Some("2026-12-01T12:00:00Z".into());
    assert!(owner_inbox_expired(&held, now));
    held.expires_at = Some("2026-12-03T00:00:00Z".into());
    assert!(!owner_inbox_expired(&held, now));
    assert!(owner_inbox_answer_ok("yes"));
    assert!(!owner_inbox_answer_ok("   "));
    assert!(!owner_inbox_answer_ok(
        &"x".repeat(OWNER_INBOX_MAX_ANSWER + 1)
    ));
    assert_eq!(
        owner_inbox_action_text(&serde_json::json!("deploy")),
        "deploy"
    );
    assert_eq!(
        owner_inbox_action_text(&serde_json::json!({"summary": "Push main"})),
        "Push main"
    );
}

#[test]
fn earlier_questions_fold_by_agent_and_severity_without_settling() {
    let mut data = OwnerInboxData::default();
    let mut rows = mixed();
    for row in &mut rows {
        row.requester_agent_id = Some("a".into());
    }
    let mut old = rows.iter().find(|i| i.request_id == Q_NEW).unwrap().clone();
    old.request_id = "huq_earlier01".into();
    old.created_at = "2026-12-01T00:00:01Z".into();
    let mut other = old.clone();
    other.request_id = "huq_other0001".into();
    other.requester_agent_id = Some("b".into());
    rows.extend([old, other]);
    data.apply(state(rows, 1));
    assert_eq!(data.count(), 5);
    assert_eq!(ids(&data), ["huq_other0001", Q_NEW, P_URGENT, Q_OLD]);
    assert_eq!(data.earlier_count(), 1);
    data.filter = OwnerInboxFilter::Approvals;
    assert_eq!(data.earlier_count(), 0);
    assert_eq!(ids(&data), [P_URGENT]);
    data.filter = OwnerInboxFilter::Questions;
    data.show_earlier = true;
    assert_eq!(ids(&data).len(), 4);
    data.show_earlier = false;
    assert!(data.open_item("huq_earlier01"));
    assert_eq!(ids(&data).len(), 4);
    data.open = None;
    data.settle(Q_NEW);
    assert!(ids(&data).contains(&"huq_earlier01"));
}
