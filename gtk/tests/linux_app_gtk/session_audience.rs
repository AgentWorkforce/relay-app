//! Who may read an uploaded session (`ui/transcript/audience.rs` and
//! `ui/agent_chats/table/labels.rs`): the details panel's "Who can read"
//! section, the header's audience badge and the label under the session's
//! name in the table. The Mac's `SessionAudienceModelTests` and
//! `SessionAudienceModelTests` cover the same.

use super::*;
use agent_relay_app::models::{
    AudienceSection, LocalSessionRow, AUDIENCE_MAKE_PRIVATE, AUDIENCE_REMOVE, AUDIENCE_SHARE_PERSON,
};
use agent_relay_desktop_core::contract::method as desktop_method;

fn audience(private: bool) -> Value {
    json!({
        "version": 3, "private": private,
        "summary": if private { "Private: only you and your agents can read this session." } else { "Shared with Design and Finn." },
        "label": if private { "Private" } else { "Shared with Design +1" },
        "team_sync": false,
        "people": if private { json!([]) } else { json!([{"user_id": "u-finn", "label": "Finn", "email": "finn@example.com", "member": true}]) },
        "policy_readers": false,
        "can_make_private": !private, "can_share_workspace": false, "can_edit_people": true,
    })
}

fn uploaded(id: &str, status: &str) -> LocalSessionRow {
    LocalSessionRow {
        upload: Some(
            serde_json::from_value(upload_row("codex", id, "Fix login", "/w/api", true, status))
                .unwrap(),
        ),
        relay: None,
    }
}

fn section(case: &Case) -> AudienceSection {
    case.app
        .shell()
        .unwrap()
        .pages
        .sessions
        .transcript
        .audience
        .section()
}

fn badge(case: &Case) -> Option<String> {
    let shell = case.app.shell().unwrap();
    let badge = &shell.pages.sessions.transcript.audience.badge;
    badge.is_visible().then(|| badge.text().to_string())
}

fn answer_groups(core: &FakeCore) {
    core.answer("sessions.tags", json!({"tags": []}));
    core.answer(
        "sessions.access_groups.list",
        check::<desktop_method::SessionAccessGroupsList>(json!({"outcome": "ok", "groups": []})),
    );
    core.answer(
        "sessions.access_groups.directory",
        json!({"outcome": "ok", "groups": []}),
    );
}

fn owners_section_shows_the_audience_and_makes_it_private(runtime: &tokio::runtime::Runtime) {
    // The core offers the audience methods from the start.
    let case = Case::with(runtime, |core| {
        answer_groups(core);
        core.answer(
            "sessions.audience",
            check::<desktop_method::SessionsAudience>(json!({"ok": true, "audience": audience(false)})),
        );
        core.answer(
            "sessions.audience.change",
            Answer::with(|params: Value| async move {
                let private = params["action"] == "make_private";
                Ok(json!({"ok": true, "audience": audience(private)}))
            }),
        );
    });
    case.sign_in();
    case.app.go(Page::Sessions);
    open_in_chat(&case, &uploaded("one", "uploaded"));
    case.pump(|case| matches!(section(case), AudienceSection::Shown { .. }));
    let shell = case.app.shell().unwrap();
    let root = &shell.pages.sessions.transcript.audience.root;
    assert!(root.is_visible());
    let shown = labels(root);
    assert!(shown.contains(&"Who can read".to_string()));
    assert!(shown.contains(&"Shared with Design and Finn.".to_string()));
    // A person is shared with by email from the session's own panel.
    assert_eq!(buttons(root, AUDIENCE_REMOVE).len(), 1);
    assert_eq!(buttons(root, AUDIENCE_SHARE_PERSON).len(), 1);
    assert_eq!(case.called("sessions.audience")[0]["session_id"], "one");
    case.pump(|case| badge(case).is_some());
    assert_eq!(badge(&case).as_deref(), Some("Shared with Design +1"));
    let lists = case.called("sessions.access_groups.list").len();

    buttons(root, AUDIENCE_MAKE_PRIVATE)[0].emit_clicked();
    case.pump(|case| {
        matches!(section(case), AudienceSection::Shown { ref audience, busy: false, .. } if audience.private)
    });
    let change = &case.called("sessions.audience.change")[0];
    assert_eq!(change["action"], "make_private");
    assert_eq!(change["session_id"], "one");
    assert!(buttons(root, AUDIENCE_MAKE_PRIVATE).is_empty());
    assert_eq!(badge(&case).as_deref(), Some("Private"));
    // Making it private removed its groups: the chips read them again.
    case.pump(|case| case.called("sessions.access_groups.list").len() > lists);
}

fn someone_elses_or_an_unuploaded_session_offers_nothing(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        answer_groups(core);
        core.answer(
            "sessions.audience",
            json!({"ok": false, "code": "not_owner",
                "message": "Only the session's owner can change who can read it."}),
        );
    });
    case.sign_in();
    case.app.go(Page::Sessions);
    open_in_chat(&case, &uploaded("one", "uploaded"));
    case.pump(|case| matches!(section(case), AudienceSection::ReadOnly(_)));
    let shell = case.app.shell().unwrap();
    let root = &shell.pages.sessions.transcript.audience.root;
    assert!(
        labels(root).contains(&"Only the session's owner can change who can read it.".to_string())
    );
    assert!(buttons(root, AUDIENCE_MAKE_PRIVATE).is_empty());
    assert!(buttons(root, AUDIENCE_SHARE_PERSON).is_empty());
    assert_eq!(badge(&case), None);

    let calls = case.called("sessions.audience").len();
    open_in_chat(&case, &uploaded("two", "uploading"));
    case.settle();
    assert_eq!(section(&case), AudienceSection::Hidden);
    assert!(!root.is_visible());
    assert_eq!(case.called("sessions.audience").len(), calls);
}

fn uploaded_rows_are_labeled_with_who_can_read_them(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        core.answer(
            "sessions.audience.labels",
            check::<desktop_method::SessionsAudienceLabels>(json!({"labels": [
                {"session_id": "one", "label": "Shared with Design"},
            ]})),
        );
    });
    case.sign_in();
    case.app.go(Page::Sessions);
    case.pump(|case| !case.called("sessions.audience.labels").is_empty());
    // Only uploaded sessions are asked for, once.
    assert_eq!(
        case.called("sessions.audience.labels")[0]["session_ids"],
        json!(["one"])
    );
    let window = case.app.window();
    case.pump(|_| labels(window).contains(&"Shared with Design".to_string()));
    case.settle();
    assert_eq!(case.called("sessions.audience.labels").len(), 1);
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "owners_section_shows_the_audience_and_makes_it_private",
        owners_section_shows_the_audience_and_makes_it_private,
    ),
    (
        "someone_elses_or_an_unuploaded_session_offers_nothing",
        someone_elses_or_an_unuploaded_session_offers_nothing,
    ),
    (
        "uploaded_rows_are_labeled_with_who_can_read_them",
        uploaded_rows_are_labeled_with_who_can_read_them,
    ),
];
