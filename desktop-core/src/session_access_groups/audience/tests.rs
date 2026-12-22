use super::*;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Answers by method and path, in order; records every request.
#[derive(Default)]
struct Fake {
    answers: Mutex<VecDeque<(&'static str, String, Result<Answer, Unreachable>)>>,
    sent: Mutex<Vec<(&'static str, String, Option<Value>)>>,
}

impl Fake {
    fn on(self, method: &'static str, path: &str, status: u16, body: Value) -> Self {
        self.answers
            .lock()
            .unwrap()
            .push_back((method, path.into(), Ok(Answer { status, body })));
        self
    }

    fn fail(self, method: &'static str, path: &str) -> Self {
        self.answers
            .lock()
            .unwrap()
            .push_back((method, path.into(), Err(Unreachable::default())));
        self
    }

    fn writes(&self) -> Vec<(&'static str, String, Option<Value>)> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(method, _, _)| *method != "GET")
            .cloned()
            .collect()
    }
}

impl Transport for Fake {
    fn send(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Answer, Unreachable>> {
        self.sent.lock().unwrap().push((method, path.clone(), body));
        let mut answers = self.answers.lock().unwrap();
        let index = answers
            .iter()
            .position(|(m, p, _)| *m == method && *p == path)
            .unwrap_or_else(|| panic!("unexpected {method} {path}"));
        let (_, _, answer) = answers.remove(index).unwrap();
        Box::pin(async move { answer })
    }
}

const BASE: &str = "/sessions/s%2F1/access";
const TEAM: &str = "00000000-0000-0000-0000-00000000000a";

fn card(version: u64, mode: &str, groups: Value, members: Value) -> Value {
    json!({"access": {
        "sessionId": "s/1", "runtime": true, "reset": false, "version": version,
        "mode": mode, "gid": 7, "groups": groups, "members": members,
        "label": null, "updatedAt": null,
    }})
}

fn private_card(version: u64) -> Value {
    card(version, "600", json!([]), json!([]))
}

fn named(entries: Value) -> Value {
    json!({"access": {}, "groups": entries})
}

fn design() -> Value {
    json!([{"groupId": TEAM, "group_id": TEAM, "display_name": "Design", "gid": 41, "perm": "r", "state": "active"}])
}

fn finn(perm: &str) -> Value {
    json!({"userId": "u-finn", "email": "finn@example.com", "name": "Finn", "perm": perm, "member": true})
}

/// One full read: card, named groups and team sync.
fn reading(fake: Fake, card: Value, groups: Value, team_sync: Option<bool>) -> Fake {
    let fake =
        fake.on("GET", BASE, 200, card)
            .on("GET", &format!("{BASE}/groups"), 200, named(groups));
    match team_sync {
        Some(on) => fake.on(
            "GET",
            "/session-audience",
            200,
            json!({"teamSync": on, "defaultAudience": "single_team"}),
        ),
        None => fake.on("GET", "/session-audience", 503, json!({})),
    }
}

fn request(action: SessionAudienceAction) -> SessionAudienceChange {
    SessionAudienceChange {
        session_id: "s/1".into(),
        action,
        email: None,
        user_id: None,
    }
}

fn read_audience(fake: &Fake) -> SessionAudienceAnswer {
    block_on(show(fake, "s/1"))
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn a_private_session_offers_sharing_but_not_private() {
    let fake = reading(Fake::default(), private_card(3), json!([]), Some(false));
    let reply = read_audience(&fake);
    assert!(reply.ok);
    let audience = reply.audience.unwrap();
    assert!(audience.private);
    assert_eq!(audience.summary, card::PRIVATE_SUMMARY);
    assert!(!audience.can_make_private);
    assert!(!audience.can_share_workspace);
    assert!(audience.can_edit_people);
    assert!(fake.writes().is_empty());
}

#[test]
fn shared_readers_are_named_and_policy_readers_are_counted() {
    let groups =
        json!([{"gid": 41, "perm": "r"}, {"gid": 9, "perm": "r"}, {"gid": 50, "perm": "w"}]);
    let members = json!([finn("r"), {"userId": "u-gone", "perm": "r", "member": false}]);
    let fake = reading(
        Fake::default(),
        card(4, "640", groups, members),
        design(),
        Some(true),
    );
    let audience = read_audience(&fake).audience.unwrap();
    assert!(!audience.private);
    assert!(audience.policy_readers);
    assert_eq!(audience.label, "Shared with Design +2");
    assert_eq!(audience.people.len(), 2);
    assert_eq!(audience.people[1].label, "Former member");
    assert_eq!(
        audience.summary,
        "Shared with Design, Finn and others your workspace's policy allows."
    );
    assert!(audience.can_make_private && audience.can_share_workspace);
}

#[test]
fn a_retired_group_reads_nothing() {
    let groups = json!([{"gid": 41, "perm": "rw"}]);
    let retired = json!([{"groupId": TEAM, "display_name": "Design", "gid": 41, "perm": "rw", "state": "tombstoned"}]);
    let fake = reading(
        Fake::default(),
        card(1, "600", groups, json!([])),
        retired,
        Some(false),
    );
    let audience = read_audience(&fake).audience.unwrap();
    assert!(audience.private);
    assert_eq!(audience.label, "Private");
}

#[test]
fn a_non_owner_is_told_only_the_owner_can_change_it() {
    let fake = Fake::default().on(
        "GET",
        BASE,
        403,
        json!({"error": "not_access_admin", "message": "x"}),
    );
    let reply = read_audience(&fake);
    assert!(!reply.ok);
    assert_eq!(reply.code.as_deref(), Some("not_owner"));
    assert_eq!(
        reply.message.as_deref(),
        Some("Only the session's owner can change who can read it.")
    );
    assert!(reply.audience.is_none());
}

#[test]
fn read_failures_have_stable_codes() {
    for (status, error, code) in [
        (404, "session_access_not_configured", "not_configured"),
        (404, "not_found", "not_found"),
        (403, "handoff_not_exchanged", "sign_in_required"),
        (503, "session_access_unavailable", "unavailable"),
        (401, "", "sign_in_required"),
    ] {
        let fake = Fake::default().on(
            "GET",
            BASE,
            status,
            json!({"error": error, "message": "secret"}),
        );
        let reply = read_audience(&fake);
        assert_eq!(reply.code.as_deref(), Some(code), "{status} {error}");
        assert!(!reply.message.unwrap().contains("secret"));
    }
    let fake = Fake::default().fail("GET", BASE);
    assert_eq!(read_audience(&fake).code.as_deref(), Some("unavailable"));
    let fake = Fake::default().on("GET", BASE, 200, json!({"access": {"mode": "6"}}));
    assert_eq!(read_audience(&fake).code.as_deref(), Some("unavailable"));
}

#[test]
fn an_older_control_plane_without_team_settings_is_team_sync_off() {
    let fake = Fake::default()
        .on("GET", BASE, 200, private_card(1))
        .on(
            "GET",
            &format!("{BASE}/groups"),
            404,
            json!({"error": "group_directory_unavailable"}),
        )
        .on("GET", "/session-audience", 404, json!({}));
    let audience = read_audience(&fake).audience.unwrap();
    assert_eq!(audience.team_sync, Some(false));
    assert!(!audience.can_share_workspace);
}

#[test]
fn make_private_puts_the_private_audience_and_reads_again() {
    let shared = card(
        5,
        "600",
        json!([{"gid": 41, "perm": "r"}]),
        json!([finn("r")]),
    );
    let fake = reading(Fake::default(), shared, design(), Some(true)).on(
        "PUT",
        &format!("{BASE}/audience"),
        200,
        private_card(6),
    );
    let fake = reading(fake, private_card(6), json!([]), Some(true));
    let reply = block_on(change(&fake, &request(SessionAudienceAction::MakePrivate)));
    assert!(reply.ok);
    assert!(reply.audience.unwrap().private);
    assert_eq!(
        fake.writes(),
        vec![(
            "PUT",
            format!("{BASE}/audience"),
            Some(json!({"audience": "private"}))
        )]
    );
}

#[test]
fn an_already_private_session_sends_nothing() {
    let fake = reading(Fake::default(), private_card(2), json!([]), Some(true));
    let reply = block_on(change(&fake, &request(SessionAudienceAction::MakePrivate)));
    assert!(reply.ok);
    assert!(fake.writes().is_empty());
}

#[test]
fn sharing_with_the_workspace_keeps_the_people_who_read() {
    let members = json!([finn("r"), {"userId": "u-w", "email": "w@example.com", "perm": "w", "member": true}]);
    let fake = reading(
        Fake::default(),
        card(5, "600", json!([]), members),
        json!([]),
        Some(true),
    )
    .on("PUT", &format!("{BASE}/audience"), 200, private_card(6));
    let fake = reading(fake, private_card(6), json!([]), Some(true));
    assert!(
        block_on(change(
            &fake,
            &request(SessionAudienceAction::ShareWorkspace)
        ))
        .ok
    );
    assert_eq!(
        fake.writes()[0].2,
        Some(json!({"audience": "workspace", "members": ["finn@example.com"]}))
    );
}

#[test]
fn the_workspace_is_not_offered_without_team_sync() {
    let fake = reading(Fake::default(), private_card(2), json!([]), Some(false));
    let reply = block_on(change(
        &fake,
        &request(SessionAudienceAction::ShareWorkspace),
    ));
    assert_eq!(reply.code.as_deref(), Some("invalid_request"));
    assert!(reply.audience.is_some());
    assert!(fake.writes().is_empty());
}

#[test]
fn adding_a_person_patches_the_whole_list_at_the_read_version() {
    let members = json!([finn("r"), {"userId": "u-w", "email": "w@example.com", "perm": "w", "member": true}]);
    let fake = reading(
        Fake::default(),
        card(8, "600", json!([]), members),
        json!([]),
        Some(true),
    )
    .on("PATCH", BASE, 200, private_card(9));
    let fake = reading(fake, private_card(9), json!([]), Some(true));
    let mut add = request(SessionAudienceAction::AddPerson);
    add.email = Some(" ana@example.com ".into());
    assert!(block_on(change(&fake, &add)).ok);
    assert_eq!(
        fake.writes()[0].2,
        Some(json!({
            "members": [
                {"email": "finn@example.com", "perm": "r"},
                {"email": "w@example.com", "perm": "w"},
                {"email": "ana@example.com", "perm": "r"},
            ],
            "reason": "desktop audience: share with a person",
            "expectedVersion": 8,
        }))
    );
}

#[test]
fn adding_a_writer_gives_them_read_and_a_reader_is_left_alone() {
    let members = json!([{"userId": "u-w", "email": "w@example.com", "perm": "w", "member": true}]);
    let fake = reading(
        Fake::default(),
        card(8, "600", json!([]), members),
        json!([]),
        Some(true),
    )
    .on("PATCH", BASE, 200, private_card(9));
    let fake = reading(fake, private_card(9), json!([]), Some(true));
    let mut add = request(SessionAudienceAction::AddPerson);
    add.email = Some("W@example.com".into());
    assert!(block_on(change(&fake, &add)).ok);
    assert_eq!(
        fake.writes()[0].2.as_ref().unwrap()["members"],
        json!([{"email": "w@example.com", "perm": "rw"}])
    );

    let fake = reading(
        Fake::default(),
        card(8, "600", json!([]), json!([finn("r")])),
        json!([]),
        Some(true),
    );
    add.email = Some("finn@example.com".into());
    assert!(block_on(change(&fake, &add)).ok);
    assert!(fake.writes().is_empty());
}

#[test]
fn malformed_emails_and_unknown_members_are_refused() {
    for bad in ["", "no-at-sign", "a b@example.com", "@example.com"] {
        let fake = reading(Fake::default(), private_card(1), json!([]), Some(true));
        let mut add = request(SessionAudienceAction::AddPerson);
        add.email = Some(bad.into());
        assert_eq!(
            block_on(change(&fake, &add)).code.as_deref(),
            Some("invalid_request"),
            "{bad}"
        );
    }
    let fake = reading(Fake::default(), private_card(1), json!([]), Some(true)).on(
        "PATCH",
        BASE,
        400,
        json!({"error": "unknown_members", "emails": ["x@example.com"]}),
    );
    let mut add = request(SessionAudienceAction::AddPerson);
    add.email = Some("x@example.com".into());
    let reply = block_on(change(&fake, &add));
    assert_eq!(reply.code.as_deref(), Some("unknown_member"));
    assert!(reply.audience.is_some());
}

#[test]
fn removing_a_person_keeps_an_administrators_write() {
    let members = json!([finn("rw"), {"userId": "u-gone", "perm": "r", "member": false}, {"userId": "u-a", "email": "a@example.com", "perm": "r", "member": true}]);
    let fake = reading(
        Fake::default(),
        card(8, "600", json!([]), members),
        json!([]),
        Some(true),
    )
    .on("PATCH", BASE, 200, private_card(9));
    let fake = reading(fake, private_card(9), json!([]), Some(true));
    let mut remove = request(SessionAudienceAction::RemovePerson);
    remove.user_id = Some("u-finn".into());
    assert!(block_on(change(&fake, &remove)).ok);
    assert_eq!(
        fake.writes()[0].2.as_ref().unwrap()["members"],
        json!([{"email": "finn@example.com", "perm": "w"}, {"email": "a@example.com", "perm": "r"}])
    );
}

#[test]
fn people_are_locked_while_a_former_member_holds_a_write() {
    let members = json!([{"userId": "u-gone", "perm": "w", "member": false}, finn("r")]);
    let fake = reading(
        Fake::default(),
        card(8, "600", json!([]), members),
        json!([]),
        Some(true),
    );
    let mut remove = request(SessionAudienceAction::RemovePerson);
    remove.user_id = Some("u-finn".into());
    let reply = block_on(change(&fake, &remove));
    assert_eq!(reply.code.as_deref(), Some("invalid_request"));
    assert!(!reply.audience.unwrap().can_edit_people);
}

#[test]
fn a_version_conflict_reads_again_and_retries_once() {
    let mut add = request(SessionAudienceAction::AddPerson);
    add.email = Some("ana@example.com".into());
    let conflict = json!({"error": "conflict", "currentVersion": 9});
    let fake = reading(Fake::default(), private_card(8), json!([]), Some(true)).on(
        "PATCH",
        BASE,
        409,
        conflict.clone(),
    );
    let fake = reading(fake, private_card(9), json!([]), Some(true)).on(
        "PATCH",
        BASE,
        200,
        private_card(10),
    );
    let fake = reading(fake, private_card(10), json!([]), Some(true));
    assert!(block_on(change(&fake, &add)).ok);
    let versions: Vec<Value> = fake
        .writes()
        .iter()
        .map(|w| w.2.as_ref().unwrap()["expectedVersion"].clone())
        .collect();
    assert_eq!(versions, vec![json!(8), json!(9)]);

    // Twice: the person is told it changed, with the access as it is now.
    let fake = reading(Fake::default(), private_card(8), json!([]), Some(true)).on(
        "PATCH",
        BASE,
        409,
        conflict.clone(),
    );
    let fake =
        reading(fake, private_card(9), json!([]), Some(true)).on("PATCH", BASE, 409, conflict);
    let fake = reading(fake, private_card(10), json!([]), Some(true));
    let reply = block_on(change(&fake, &add));
    assert_eq!(reply.code.as_deref(), Some("changed"));
    assert_eq!(reply.audience.unwrap().version, 10);
}

#[test]
fn an_unconfirmed_write_says_it_may_have_applied() {
    let fake = reading(
        Fake::default(),
        card(5, "640", json!([]), json!([])),
        json!([]),
        Some(true),
    )
    .on(
        "PUT",
        &format!("{BASE}/audience"),
        504,
        json!({"error": "session_access_outcome_unknown"}),
    );
    let fake = reading(fake, private_card(6), json!([]), Some(true));
    let reply = block_on(change(&fake, &request(SessionAudienceAction::MakePrivate)));
    assert_eq!(reply.code.as_deref(), Some("outcome_unknown"));
    assert!(reply.audience.unwrap().private);

    let fake = reading(
        Fake::default(),
        card(5, "640", json!([]), json!([])),
        json!([]),
        Some(true),
    )
    .fail("PUT", &format!("{BASE}/audience"))
    .on("GET", BASE, 503, json!({}));
    let reply = block_on(change(&fake, &request(SessionAudienceAction::MakePrivate)));
    assert_eq!(reply.code.as_deref(), Some("outcome_unknown"));
    assert!(reply.audience.is_none());
}

#[test]
fn write_refusals_keep_the_current_view() {
    for (status, error, code) in [
        (403, "not_access_admin", "not_owner"),
        (403, "not_in_team", "refused"),
        (409, "team_sync_off", "changed"),
        (404, "unknown_team", "changed"),
        (400, "invalid_request", "refused"),
        (429, "rate_limited", "unavailable"),
    ] {
        let fake = reading(
            Fake::default(),
            card(5, "640", json!([]), json!([])),
            json!([]),
            Some(true),
        )
        .on(
            "PUT",
            &format!("{BASE}/audience"),
            status,
            json!({"error": error}),
        );
        let reply = block_on(change(&fake, &request(SessionAudienceAction::MakePrivate)));
        assert_eq!(reply.code.as_deref(), Some(code), "{status} {error}");
        assert_eq!(reply.audience.unwrap().version, 5);
    }
}

#[test]
fn an_unknown_team_sync_does_not_offer_the_workspace() {
    let fake = reading(Fake::default(), private_card(1), json!([]), None);
    let audience = read_audience(&fake).audience.unwrap();
    assert_eq!(audience.team_sync, None);
    assert!(!audience.can_share_workspace);
}

#[test]
fn session_ids_are_bounded_and_encoded_as_one_segment() {
    for bad in [" ", "a\u{7}"] {
        assert_eq!(
            block_on(show(&Fake::default(), bad)).code.as_deref(),
            Some("invalid_request")
        );
        let mut asked = request(SessionAudienceAction::MakePrivate);
        asked.session_id = bad.into();
        assert_eq!(
            block_on(change(&Fake::default(), &asked)).code.as_deref(),
            Some("invalid_request")
        );
    }
    assert_eq!(access_path("s/1").as_deref(), Some(BASE));
}

#[test]
fn labels_name_the_first_reader_and_count_the_rest() {
    assert_eq!(card::label(&[], false), "Private");
    assert_eq!(card::label(&[], true), "Shared by workspace policy");
    assert_eq!(card::label(&["Design".into()], false), "Shared with Design");
    assert_eq!(
        card::label(&["Design".into()], true),
        "Shared with Design +1"
    );
    assert_eq!(
        card::label(
            &["Design".into(), "jo@example.com".into(), "Finn".into()],
            false
        ),
        "Shared with Design +2"
    );
}

#[test]
fn labels_are_read_per_session_and_outages_are_left_out() {
    let shared = card(5, "600", json!([{"gid": 41, "perm": "r"}]), json!([]));
    let fake = Fake::default()
        .on("GET", BASE, 200, shared)
        .on("GET", &format!("{BASE}/groups"), 200, named(design()))
        .on("GET", "/sessions/mine/access", 200, private_card(1))
        .on("GET", "/sessions/mine/access/groups", 200, named(json!([])))
        .on(
            "GET",
            "/sessions/theirs/access",
            403,
            json!({"error": "not_access_admin"}),
        )
        .on("GET", "/sessions/down/access", 503, json!({}))
        .fail("GET", "/sessions/gone/access");
    let ids = ["s/1", "mine", "theirs", "down", "gone", "mine"].map(String::from);
    let answer = block_on(labels(&fake, &ids));
    let got: Vec<(&str, Option<&str>)> = answer
        .labels
        .iter()
        .map(|label| (label.session_id.as_str(), label.label.as_deref()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("s/1", Some("Shared with Design")),
            ("mine", Some("Private")),
            ("theirs", None)
        ]
    );
    // No team-sync read and no writes: a label costs two reads at most.
    assert!(fake
        .sent
        .lock()
        .unwrap()
        .iter()
        .all(|(method, path, _)| *method == "GET" && path.starts_with("/sessions/")));
}

#[test]
fn a_label_call_reads_at_most_fifty_sessions() {
    let ids: Vec<String> = (0..60).map(|n| format!("x{n}")).collect();
    let mut fake = Fake::default();
    for id in &ids[..LABELS_MAX] {
        fake = fake.on(
            "GET",
            &format!("/sessions/{id}/access"),
            404,
            json!({"error": "not_found"}),
        );
    }
    assert_eq!(block_on(labels(&fake, &ids)).labels.len(), LABELS_MAX);
}
