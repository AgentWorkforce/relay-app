use super::*;
use agent_relay_desktop_core::contract::owner_inbox::OwnerInboxChoice;
use agent_relay_desktop_core::contract::owner_inbox::OwnerInboxSeverity;

fn item(id: &str, kind: OwnerInboxKind, severity: OwnerInboxSeverity, at: &str) -> OwnerInboxItem {
    OwnerInboxItem {
        kind,
        request_id: id.into(),
        severity,
        requester_name: Some("builder".into()),
        requester_agent_id: None,
        question: (kind == OwnerInboxKind::Question).then(|| "Synthetic question?".into()),
        choices: Vec::new(),
        multi_select: false,
        allow_other: false,
        source: None,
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
fn each_agents_requests_stay_together_as_separate_rows() {
    use OwnerInboxKind::*;
    use OwnerInboxSeverity::*;
    let question = |id: &str, agent: &str, second: u32, severity| {
        let mut row = item(id, Question, severity, &format!("2026-12-01T00:00:0{second}Z"));
        row.requester_agent_id = Some(agent.into());
        row
    };
    let mut data = OwnerInboxData::default();
    data.apply(state(
        vec![
            question("old", "a", 1, Blocking),
            question("new", "a", 5, Blocking),
            question("other", "b", 2, Blocking),
            question("normal", "a", 0, Normal),
            item(P_URGENT, Approval, Urgent, "2026-12-01T00:00:02Z"),
        ],
        1,
    ));
    assert_eq!(data.count(), 5);
    assert_eq!(ids(&data), ["old", "new", "normal", "other", P_URGENT]);
    data.filter = OwnerInboxFilter::Approvals;
    assert_eq!(ids(&data), [P_URGENT]);
}

#[test]
fn a_held_decision_is_sent_only_for_the_request_as_shown() {
    let mut shown = item(
        P_URGENT,
        OwnerInboxKind::Approval,
        OwnerInboxSeverity::Urgent,
        "2026-12-01T00:00:00Z",
    );
    shown.actions = vec![serde_json::json!({
        "summary": "Publish change",
        "command": "git push origin test",
        "conditions": {"head_sha": "0".repeat(40)},
    })];
    shown.expires_at = Some("2026-12-02T00:00:00Z".into());
    let before = DateTime::parse_from_rfc3339("2026-12-01T12:00:00Z").unwrap().to_utc();
    let after = DateTime::parse_from_rfc3339("2026-12-03T00:00:00Z").unwrap().to_utc();
    assert!(owner_inbox_still_as_shown(&shown, Some(&shown), before));
    let mut notified = shown.clone();
    notified.alerted = true;
    assert!(
        owner_inbox_still_as_shown(&shown, Some(&notified), before),
        "Notification delivery does not change the actions"
    );
    let mut changed = notified.clone();
    changed.actions = vec![serde_json::json!("Changed action")];
    assert!(!owner_inbox_still_as_shown(&shown, Some(&changed), before));
    assert!(!owner_inbox_still_as_shown(&shown, None, before));
    assert!(!owner_inbox_still_as_shown(&shown, Some(&shown), after));
    let raw = owner_inbox_raw(&shown);
    assert!(raw.contains("git push origin test") && raw.contains("head_sha"));
}

#[test]
fn the_card_reads_agent_relay_actions_and_falls_back_to_their_words() {
    use serde_json::json;
    let push = json!({"class": "push", "target": "acme/web:fix@abc123", "conditions": {"head_sha": "abc123"}});
    let parsed = OwnerInboxAction::new(&push);
    assert_eq!(parsed.verb, "Push");
    assert_eq!(parsed.target, "acme/web:fix@abc123");
    assert_eq!(parsed.note.as_deref(), Some("head_sha: abc123"));
    assert_eq!(
        OwnerInboxAction::new(&json!({"class": "secret_write", "target": "API_KEY"})).sentence(),
        "Secret write API_KEY"
    );
    assert_eq!(
        OwnerInboxAction::new(&json!({"kind": "command", "command": "make test"})).sentence(),
        "Command make test"
    );
    assert_eq!(OwnerInboxAction::new(&json!("deploy")).sentence(), "deploy");
    let mut approval = item(
        P_URGENT,
        OwnerInboxKind::Approval,
        OwnerInboxSeverity::Normal,
        "2026-12-01T00:00:00Z",
    );
    approval.actions = vec![push];
    assert_eq!(owner_inbox_title(&approval), "Push acme/web:fix@abc123");
    let question = item(Q_OLD, OwnerInboxKind::Question, OwnerInboxSeverity::Normal, "2026-12-01T00:00:00Z");
    assert_eq!(owner_inbox_title(&question), "Synthetic question?");
    let now = DateTime::parse_from_rfc3339("2026-12-01T01:30:00Z").unwrap().to_utc();
    assert_eq!(owner_inbox_ago(&approval, now), "1h");
    assert_eq!(owner_inbox_ago(&approval, now - chrono::Duration::seconds(5390)), "now");
    let mut expiring = approval.clone();
    expiring.severity = OwnerInboxSeverity::Urgent;
    expiring.expires_at = Some("2026-12-01T01:41:10Z".into());
    assert_eq!(owner_inbox_minutes_until(&expiring, now), Some(12));
    assert_eq!(owner_inbox_expires_clock(&expiring, &Utc).as_deref(), Some("01:41"));
    assert!(owner_inbox_urgent(&expiring));
    assert_eq!(owner_inbox_no_matches("deploy"), "No matches for \u{201C}deploy\u{201D}");
}

#[test]
fn bidi_controls_are_written_out_in_an_approval_and_the_request_stays_as_sent() {
    use serde_json::json;
    let mut approval = item(P_URGENT, OwnerInboxKind::Approval, OwnerInboxSeverity::Normal, "2026-12-01T00:00:00Z");
    approval.requester_name = Some("build\u{202E}er".into());
    let action = json!({
        "class": "de\u{200F}ploy",
        "target": "web:\u{202E}gnigats",
        "conditions": {"he\u{2066}ad": "abc\u{2069}"},
    });
    approval.actions = vec![action.clone(), json!("make \u{061C}test")];
    let shown = owner_inbox_actions(&approval);
    assert_eq!(shown[0].verb, "De\\u{200F}ploy");
    assert_eq!(shown[0].target, "web:\\u{202E}gnigats");
    assert_eq!(shown[0].note.as_deref(), Some("he\\u{2066}ad: abc\\u{2069}"));
    assert_eq!(shown[1].target, "make \\u{061C}test");
    assert_eq!(owner_inbox_title(&approval), "De\\u{200F}ploy web:\\u{202E}gnigats");
    assert_eq!(owner_inbox_requester(&approval), "build\\u{202E}er");
    let raw = owner_inbox_raw(&approval);
    assert!(raw.contains("web:\\u{202E}gnigats") && !raw.contains('\u{202E}'), "{raw}");
    // What was sent is kept, to match its session and to see a change.
    assert_eq!(approval.actions[0], action);
    // Right-to-left text itself stays as it is.
    assert_eq!(OwnerInboxAction::new(&json!("العربية")).target, "العربية");
}

#[test]
fn holding_selects_the_next_and_undo_brings_it_back() {
    let mut data = OwnerInboxData::default();
    data.apply(state(mixed(), 1));
    assert_eq!(data.selected().as_deref(), Some(Q_NEW), "The first row is selected");
    data.step(1);
    assert_eq!(data.selected().as_deref(), Some(P_URGENT));
    assert!(data.hold(P_URGENT, OwnerInboxOutcomeWord::Approved, None).is_some());
    assert!(
        data.hold(Q_OLD, OwnerInboxOutcomeWord::Answered, Some("no".into())).is_none(),
        "One decision is held at a time"
    );
    assert_eq!(ids(&data), [Q_NEW, Q_OLD]);
    assert_eq!(data.selected().as_deref(), Some(Q_OLD), "The next request is selected");
    assert_eq!(data.tab_count(OwnerInboxTab::Waiting, OwnerInboxFilter::All), 2);
    assert_eq!(data.undo().map(|held| held.item.request_id), Some(P_URGENT.to_string()));
    assert_eq!(data.selected().as_deref(), Some(P_URGENT));
    assert_eq!(ids(&data).len(), 3);

    let last = data
        .hold(Q_OLD, OwnerInboxOutcomeWord::Answered, Some("Use main.".into()))
        .unwrap();
    assert_eq!(data.selected().as_deref(), Some(P_URGENT), "After the last, the previous one");
    assert!(data.release(last.token + 1).is_none());
    let sent = data.release(last.token).unwrap();
    data.record(sent, DateTime::UNIX_EPOCH);
    assert_eq!(data.count(), 2);
    assert_eq!(data.tab_count(OwnerInboxTab::Done, OwnerInboxFilter::All), 1);
    data.tab = OwnerInboxTab::Done;
    let decided: Vec<_> = data.decided().iter().map(|done| done.outcome).collect();
    assert_eq!(decided, [OwnerInboxOutcomeWord::Answered]);
    assert_eq!(data.decided()[0].answer.as_deref(), Some("Use main."));
    assert_eq!(data.selected().as_deref(), Some(Q_OLD));
    data.filter = OwnerInboxFilter::Approvals;
    assert!(data.decided().is_empty());
}

#[test]
fn search_matches_the_agent_or_the_title() {
    let mut data = OwnerInboxData::default();
    let mut other = item(
        "huq_region0001",
        OwnerInboxKind::Question,
        OwnerInboxSeverity::Normal,
        "2026-12-01T00:00:09Z",
    );
    other.question = Some("Which region?".into());
    other.requester_name = Some("Reviewer".into());
    let mut rows = mixed();
    rows.push(other);
    data.apply(state(rows, 1));
    data.search = "REGION".into();
    assert_eq!(ids(&data), ["huq_region0001"]);
    data.search = "reviewer".into();
    assert_eq!(ids(&data), ["huq_region0001"]);
    data.search = "builder".into();
    assert_eq!(ids(&data).len(), 3);
    data.search = "nothing like it".into();
    assert!(ids(&data).is_empty());
    assert_eq!(data.selected(), None);
}

/// A session's request card (Part B §2) shows that agent's requests
/// whatever the Inbox's search and filter: the one the session was opened
/// from while it waits, otherwise the first; held ones leave it.
#[test]
fn a_session_shows_its_agents_requests_and_the_one_it_came_from() {
    let mut data = OwnerInboxData::default();
    let mut other = item(
        "apq_other000001",
        OwnerInboxKind::Approval,
        OwnerInboxSeverity::Normal,
        "2026-12-01T00:00:01Z",
    );
    other.requester_name = Some("reviewer".into());
    let mut items = mixed();
    items.push(other.clone());
    data.apply(state(items, 1));
    data.search = "nothing matches this".into();
    data.filter = OwnerInboxFilter::Questions;
    let now = Utc::now();
    let waiting: Vec<_> = data
        .waiting_from(Some("Builder"), now)
        .iter()
        .map(|item| item.request_id.as_str())
        .collect();
    assert_eq!(waiting, [Q_NEW, P_URGENT, Q_OLD]);
    assert!(data.banner(None, None, now).is_none());
    assert!(data.banner(Some("nobody"), None, now).is_none());
    let first = data.banner(Some("builder"), None, now).unwrap();
    assert_eq!(first.item.request_id, Q_NEW);
    assert_eq!(first.more, 2);
    assert!(!first.from_inbox);
    let came = data.banner(Some("builder"), Some(Q_OLD), now).unwrap();
    assert_eq!(came.item.request_id, Q_OLD);
    assert!(came.from_inbox);
    assert!(
        !data
            .banner(Some("builder"), Some(&other.request_id), now)
            .unwrap()
            .from_inbox,
        "another agent's request is not this session's"
    );
    data.search.clear();
    data.filter = OwnerInboxFilter::All;
    assert!(data
        .hold(Q_NEW, OwnerInboxOutcomeWord::Answered, Some("Yes.".into()))
        .is_some());
    assert_eq!(
        data.held_decision(Some("BUILDER")).map(|held| held.item.request_id.as_str()),
        Some(Q_NEW)
    );
    assert!(data.held_decision(Some("reviewer")).is_none());
    let next = data.banner(Some("builder"), None, now).unwrap();
    assert_eq!(next.item.request_id, P_URGENT);
    assert_eq!(next.more, 1);
}

fn choice(id: &str, label: &str) -> OwnerInboxChoice {
    OwnerInboxChoice {
        id: id.into(),
        label: label.into(),
        description: None,
    }
}

fn asking(choices: &[(&str, &str)], multi_select: bool) -> OwnerInboxItem {
    OwnerInboxItem {
        choices: choices
            .iter()
            .map(|(id, label)| choice(id, label))
            .collect(),
        multi_select,
        ..item(
            "huq_choices01",
            OwnerInboxKind::Question,
            OwnerInboxSeverity::Urgent,
            "2026-12-21T10:00:00Z",
        )
    }
}

#[test]
fn only_an_exact_yes_no_id_pair_gets_yes_and_no() {
    for (a, b) in [
        ("yes", "no"),
        ("no", "yes"),
        ("approve", "deny"),
        ("deny", "allow"),
        ("YES", "No"),
    ] {
        let question = asking(&[(a, "First"), (b, "Second")], false);
        let OwnerInboxAnswerStyle::YesNo { yes, no } = owner_inbox_answer_style(&question) else {
            panic!("{a}/{b} is yes/no");
        };
        assert!(["yes", "approve", "allow"].contains(&yes.id.to_ascii_lowercase().as_str()));
        assert!(["no", "deny"].contains(&no.id.to_ascii_lowercase().as_str()));
    }
    // Labels never decide, and a third choice or multi-select is not yes/no.
    for (choices, multi) in [
        (vec![("a", "Yes"), ("b", "No")], false),
        (vec![("yes", "Yes"), ("maybe", "Maybe")], false),
        (vec![("approve", "Approve"), ("no", "No")], false),
        (
            vec![("yes", "Yes"), ("no", "No"), ("later", "Later")],
            false,
        ),
    ] {
        assert_eq!(
            owner_inbox_answer_style(&asking(&choices, multi)),
            OwnerInboxAnswerStyle::Pick
        );
    }
    assert_eq!(
        owner_inbox_answer_style(&asking(&[("yes", "Yes"), ("no", "No")], true)),
        OwnerInboxAnswerStyle::Tick
    );
    assert_eq!(
        owner_inbox_answer_style(&asking(&[], false)),
        OwnerInboxAnswerStyle::Text
    );
}

#[test]
fn the_source_line_names_the_harness_and_a_short_session() {
    use agent_relay_desktop_core::contract::owner_inbox::OwnerInboxSource;
    let mut question = asking(&[], false);
    assert_eq!(owner_inbox_source_line(&question), None);
    question.source = Some(OwnerInboxSource {
        harness: Some("codex".into()),
        session_id: Some("019b2f4e-77aa-4c1d".into()),
        tool: Some("request_user_input".into()),
        cwd_label: Some("relay-app".into()),
    });
    assert_eq!(
        owner_inbox_source_line(&question).as_deref(),
        Some("Agent reports: Codex · session 019b2f4e… · request_user_input · relay-app")
    );
    question.source = Some(OwnerInboxSource {
        harness: Some("some-new-cli".into()),
        session_id: Some("abc".into()),
        ..Default::default()
    });
    assert_eq!(
        owner_inbox_source_line(&question).as_deref(),
        Some("Agent reports: some-new-cli · session abc")
    );
}

#[test]
fn ticked_choices_belong_to_the_open_question_only() {
    let question = asking(&[("a", "A"), ("b", "B")], true);
    let mut data = OwnerInboxData::default();
    data.apply(state(vec![question.clone()], 1));
    assert!(data.open_item(&question.request_id));
    data.toggle_choice(&question.request_id, "a");
    data.toggle_choice(&question.request_id, "b");
    data.toggle_choice(&question.request_id, "a");
    assert_eq!(data.picked, vec!["b".to_string()]);
    data.settle(&question.request_id);
    assert!(data.picked.is_empty());
}

#[test]
fn words_that_cannot_be_sent_hold_the_ticks_back() {
    let mut question = asking(&[("a", "A"), ("b", "B")], true);
    question.allow_other = true;
    let id = question.request_id.clone();
    let mut data = OwnerInboxData::default();
    data.apply(state(vec![question.clone()], 1));
    assert!(!data.can_submit(&id, "words"), "Nothing is ticked");
    data.toggle_choice(&id, "a");
    let long = "x".repeat(OWNER_INBOX_MAX_ANSWER + 1);
    assert!(data.can_submit(&id, "  "));
    assert!(data.can_submit(&id, " only after QA "));
    assert!(!data.can_submit(&id, &long));
    assert_eq!(owner_inbox_words_beside(&question, "  "), Ok(None));
    assert_eq!(
        owner_inbox_words_beside(&question, " only after QA "),
        Ok(Some("only after QA".into()))
    );
    assert_eq!(owner_inbox_words_beside(&question, &long), Err(OwnerInboxWordsRefused));
}

#[test]
fn opening_another_question_or_none_clears_the_ticks_for_good() {
    let first = asking(&[("a", "A"), ("b", "B")], true);
    let mut second = first.clone();
    second.request_id = "huq_second0001".into();
    let mut data = OwnerInboxData::default();
    data.apply(state(vec![first.clone(), second.clone()], 1));
    data.toggle_choice(&first.request_id, "a");
    let drawn = format!("{:?}", data.drawn_from());
    data.set_open(None);
    // The same question shows, and its boxes are drawn again, unticked.
    assert_eq!(data.selected().as_deref(), Some(first.request_id.as_str()));
    assert_ne!(format!("{:?}", data.drawn_from()), drawn);
    data.toggle_choice(&first.request_id, "b");
    assert_eq!(data.picked_on(&first.request_id), ["b".to_string()]);
    assert!(data.picked_on(&second.request_id).is_empty());
    data.set_open(Some(second.request_id.clone()));
    data.set_open(Some(first.request_id.clone()));
    assert!(data.picked_on(&first.request_id).is_empty());
}

#[test]
fn a_tick_on_the_first_row_shown_opens_it_and_keeps_the_tick() {
    let question = asking(&[("a", "A"), ("b", "B")], true);
    let mut data = OwnerInboxData::default();
    data.apply(state(vec![question.clone()], 1));
    // Nothing opened yet: the detail shows the first row.
    assert_eq!(data.open, None);
    assert_eq!(data.selected().as_deref(), Some(question.request_id.as_str()));
    let drawn = format!("{:?}", data.drawn_from());
    data.toggle_choice(&question.request_id, "b");
    assert_eq!(data.open.as_deref(), Some(question.request_id.as_str()));
    assert_eq!(data.picked_on(&question.request_id), ["b".to_string()]);
    // A tick alone does not redraw the page.
    assert_eq!(format!("{:?}", data.drawn_from()), drawn);
}

#[test]
fn held_choices_show_their_labels_and_take_words_only_where_the_site_does() {
    let mut several = asking(&[("lint", "Lint"), ("test", "Test"), ("docs", "Docs")], true);
    several.allow_other = true;
    let mut data = OwnerInboxData::default();
    data.apply(state(vec![several.clone()], 1));
    // An id the agent did not offer holds nothing.
    assert!(data.hold_choices(&several.request_id, vec!["deploy".into()], None).is_none());
    let held = data
        .hold_choices(
            &several.request_id,
            vec!["docs".into(), "lint".into()],
            Some("and the changelog".into()),
        )
        .expect("held");
    // Shown as the site records it: labels in the agent's order, then the words.
    assert_eq!(held.answer.as_deref(), Some("Lint, Docs, and the changelog"));
    assert_eq!(held.choice_ids, vec!["docs".to_string(), "lint".to_string()]);
    assert_eq!(held.other.as_deref(), Some("and the changelog"));

    // A single-choice question never takes words beside its choice.
    let mut single = asking(&[("a", "A"), ("b", "B")], false);
    single.allow_other = true;
    let mut data = OwnerInboxData::default();
    data.apply(state(vec![single.clone()], 1));
    assert!(data
        .hold_choices(&single.request_id, vec!["a".into()], Some("and C".into()))
        .is_none());
    assert!(data.hold_choices(&single.request_id, vec!["a".into()], None).is_some());
}

#[test]
fn yes_and_no_keep_the_agents_label_and_description() {
    let allow = OwnerInboxChoice {
        id: "allow".into(),
        label: "Run it".into(),
        description: Some("Runs the migration on staging".into()),
    };
    assert_eq!(
        owner_inbox_choice_note(&allow, OWNER_INBOX_YES).as_deref(),
        Some("Run it \u{2014} Runs the migration on staging")
    );
    assert_eq!(owner_inbox_choice_note(&choice("no", "No"), OWNER_INBOX_NO), None);
    assert_eq!(
        owner_inbox_choice_note(&allow, &allow.label).as_deref(),
        Some("Runs the migration on staging")
    );
}

#[test]
fn return_starts_an_answer_only_where_there_is_a_field() {
    assert!(owner_inbox_takes_words(&asking(&[], false)));
    assert!(!owner_inbox_takes_words(&asking(&[("yes", "Yes"), ("no", "No")], false)));
    let mut other = asking(&[("yes", "Yes"), ("no", "No")], false);
    other.allow_other = true;
    assert!(owner_inbox_takes_words(&other));
}
