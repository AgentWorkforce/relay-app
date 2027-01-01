//! Mounted uploaded-history actions against the existing private fake Core.
use super::*;
use agent_relay_app::models::{
    LocalSessionRow, UPLOADED_CHAT_ACTION, UPLOADED_CHAT_DETAIL, UPLOADED_CHAT_LOCAL_ACTION,
    UPLOADED_CHAT_SCOPE_CHANGED, UPLOADED_CHAT_TITLE,
};
use std::sync::atomic::AtomicBool;

const A: &str = "cse_0000000000000001";
const B: &str = "cse_0000000000000002";

fn row(id: &str) -> LocalSessionRow {
    let mut upload = upload_row("claude", id, id, "/fixture/chat", true, "uploaded");
    upload["originator"] = json!("claude-desktop");
    serde_json::from_value(json!({"upload": upload, "relay": null})).unwrap()
}

fn fixture(runtime: &tokio::runtime::Runtime) -> Case {
    let case = Case::with(runtime, |core| {
        let uploads: Vec<_> = [A, B]
            .into_iter()
            .map(|id| {
                let mut upload = upload_row("claude", id, id, "/fixture/chat", true, "uploaded");
                upload["originator"] = json!("claude-desktop");
                upload
            })
            .collect();
        core.answer(
            "uploader.sessions.list",
            check::<agent_relay_desktop_core::contract::method::UploaderSessionsList>(
                json!({"sharing_mode":"selected", "sessions":uploads}),
            ),
        );
        core.answer("sessions.transcript", page(&[], None));
        core.answer(
            "sessions.cloud_transcript",
            page(&[entry("cloud", "Uploaded fixture")], None),
        );
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app.with_state(|state| {
            state.connected()
                && state.status.is_some()
                && state.sessions.len() == 2
                && state.local_sessions.len() == 3
        }) && case.app.pending_callbacks() == 0
    });
    case
}

fn entry(id: &str, text: &str) -> Value {
    json!({"id":id, "role":"user", "kind":"text", "text":text,
        "timestamp_ms":1, "truncated":false})
}

fn page(entries: &[Value], cursor: Option<&str>) -> Value {
    json!({"entries":entries, "next_cursor":cursor})
}

fn drain(case: &Case) {
    // Unlike a FakeCore handler-return flag, zero includes completion of the
    // real GLib callbacks, including callbacks discarded by generation guards.
    case.pump(|case| case.app.pending_callbacks() == 0);
}

fn action(case: &Case, label: &str) -> gtk::Button {
    buttons(case.app.window(), label)
        .into_iter()
        .find(|button| button.is_visible())
        .unwrap_or_else(|| panic!("missing visible {label} action"))
}

fn open_local(case: &Case, id: &str) {
    open_in_chat(case, &row(id));
    drain(case);
}

fn read_uploaded(case: &Case) {
    let button = action(case, UPLOADED_CHAT_ACTION);
    assert!(button.is_sensitive());
    button.emit_clicked();
}

fn body(case: &Case) -> Vec<String> {
    labels(&case.app.shell().unwrap().pages.chat.thread.messages)
}

fn assert_no_policy_changes(case: &Case) {
    for method in [
        "settings.set",
        "uploader.resume",
        "uploader.sessions.include",
        "agents.register",
        "account.sign_in",
    ] {
        assert!(
            case.called(method).is_empty(),
            "{method} is not a transcript read"
        );
    }
}

struct Held {
    gate: Arc<Notify>,
    started: Arc<AtomicBool>,
}

impl Held {
    fn answer(text: &'static str) -> (Self, Answer) {
        let gate = Arc::new(Notify::new());
        let started = Arc::new(AtomicBool::new(false));
        let answer = Answer::with({
            let gate = gate.clone();
            let started = started.clone();
            move |_| {
                let gate = gate.clone();
                let started = started.clone();
                async move {
                    started.store(true, Ordering::SeqCst);
                    gate.notified().await;
                    Ok(page(&[entry("held", text)], None))
                }
            }
        });
        (Self { gate, started }, answer)
    }

    fn wait(&self, case: &Case) {
        case.pump(|_| self.started.load(Ordering::SeqCst));
        assert!(case.app.pending_callbacks() > 0);
    }

    fn release(&self) {
        self.gate.notify_one();
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // A failed assertion must not leave the private fixture request held.
        self.gate.notify_waiters();
    }
}

fn uploaded_chat_error_and_empty_require_an_explicit_action(runtime: &tokio::runtime::Runtime) {
    for local_fails in [false, true] {
        let case = fixture(runtime);
        if local_fails {
            case.answer(
                "sessions.transcript",
                fail(ErrorKind::Internal, "Local fixture is unavailable"),
            );
        }
        open_local(&case, A);
        assert!(case.called("sessions.cloud_transcript").is_empty());
        assert!(action(&case, UPLOADED_CHAT_ACTION).is_sensitive());
        read_uploaded(&case);
        drain(&case);
        assert!(body(&case).contains(&"Uploaded fixture".to_string()));
        assert_eq!(case.called("sessions.cloud_transcript").len(), 1);
        assert_no_policy_changes(&case);
    }
}

fn uploaded_chat_opaque_pages_have_chronology_dedupe_and_provenance(
    runtime: &tokio::runtime::Runtime,
) {
    let case = fixture(runtime);
    let c = entry("c", "Uploaded C");
    case.answer(
        "sessions.cloud_transcript",
        Answer::with(move |params| {
            let response = match params["cursor"].as_str() {
                None => page(
                    &[entry("d", "Uploaded D"), c.clone()],
                    Some("opaque:older/+=="),
                ),
                Some("opaque:older/+==") => page(
                    &[
                        c.clone(),
                        entry("b", "Uploaded B"),
                        entry("a", "Uploaded A"),
                    ],
                    None,
                ),
                other => panic!("cursor must be passed through unchanged: {other:?}"),
            };
            async move { Ok(response) }
        }),
    );
    open_local(&case, A);
    read_uploaded(&case);
    drain(&case);
    let rendered: Vec<_> = body(&case)
        .into_iter()
        .filter(|label| label.starts_with("Uploaded "))
        .collect();
    assert_eq!(
        rendered,
        ["Uploaded A", "Uploaded B", "Uploaded C", "Uploaded D"]
    );
    let reads = case.called("sessions.cloud_transcript");
    assert_eq!(reads.len(), 2);
    assert!(reads[0]["cursor"].is_null());
    assert_eq!(reads[1]["cursor"], "opaque:older/+==");
    for read in reads {
        assert_eq!(read["session_id"], A);
        assert_eq!(read["source"], "claude");
        assert_eq!(read["limit"], 200);
    }
    assert!(case
        .window_labels()
        .iter()
        .any(|label| label.contains(UPLOADED_CHAT_TITLE) && label.contains(UPLOADED_CHAT_DETAIL)));
    assert!(action(&case, UPLOADED_CHAT_LOCAL_ACTION).is_sensitive());
    assert_no_policy_changes(&case);
}

fn uploaded_chat_selection_discards_a_held_response(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    let (held, answer) = Held::answer("Stale uploaded A");
    case.answer("sessions.cloud_transcript", answer);
    open_local(&case, A);
    read_uploaded(&case);
    held.wait(&case);
    // The new row has a real, independently completed read before A is released.
    open_in_chat(&case, &row(B));
    case.pump(|case| action_visible(case, UPLOADED_CHAT_ACTION));
    case.answer(
        "sessions.cloud_transcript",
        page(&[entry("b", "Current uploaded B")], None),
    );
    read_uploaded(&case);
    case.pump(|case| body(case).contains(&"Current uploaded B".to_string()));
    held.release();
    drain(&case);
    assert!(body(&case).contains(&"Current uploaded B".to_string()));
    assert!(!body(&case).contains(&"Stale uploaded A".to_string()));
    assert_eq!(case.called("sessions.cloud_transcript").len(), 2);
}

fn action_visible(case: &Case, label: &str) -> bool {
    buttons(case.app.window(), label)
        .iter()
        .any(|button| button.is_visible() && button.is_sensitive())
}

fn uploaded_chat_refresh_discards_a_held_response(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    let (held, answer) = Held::answer("Stale before refresh");
    case.answer("sessions.cloud_transcript", answer);
    open_local(&case, A);
    read_uploaded(&case);
    held.wait(&case);
    case.answer(
        "sessions.transcript",
        page(&[entry("local", "Refreshed local")], None),
    );
    let refresh = case
        .app
        .shell()
        .unwrap()
        .pages
        .sessions
        .transcript
        .refresh
        .clone();
    assert!(refresh.is_visible() && refresh.is_sensitive());
    refresh.emit_clicked();
    case.pump(|case| body(case).contains(&"Refreshed local".to_string()));
    held.release();
    drain(&case);
    assert!(body(&case).contains(&"Refreshed local".to_string()));
    assert!(!body(&case).contains(&"Stale before refresh".to_string()));
    assert!(!action_visible(&case, UPLOADED_CHAT_LOCAL_ACTION));
    assert_eq!(case.called("sessions.cloud_transcript").len(), 1);
}

fn uploaded_chat_account_roundtrip_expires_the_held_copy(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    let original_shell = case.app.shell().unwrap();
    assert!(original_shell.pages.chat.selected.borrow().is_none());
    let original_epoch = case.app.with_state(|state| state.request_identity_revision);
    let (held, answer) = Held::answer("Stale account A");
    case.answer("sessions.cloud_transcript", answer);
    open_local(&case, A);
    read_uploaded(&case);
    held.wait(&case);
    let mut b = workspace_snapshot();
    b["account"]["person"]["id"] = json!("user_2");
    case.set_state(b);
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .account()
                .person
                .as_ref()
                .is_some_and(|person| person.id.as_deref() == Some("user_2"))
        })
    });
    let b_shell = case.app.shell().unwrap();
    assert!(!Rc::ptr_eq(&original_shell, &b_shell));
    assert_eq!(case.app.page(), Page::Sessions);
    assert_eq!(
        case.app.with_state(|state| state.request_identity_revision),
        original_epoch.wrapping_add(1)
    );
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .account()
                .person
                .as_ref()
                .is_some_and(|person| person.id.as_deref() == Some("user_1"))
        })
    });
    let returned_shell = case.app.shell().unwrap();
    assert!(!Rc::ptr_eq(&b_shell, &returned_shell));
    assert_eq!(case.app.page(), Page::Sessions);
    assert_eq!(
        case.app.with_state(|state| state.request_identity_revision),
        original_epoch.wrapping_add(2)
    );
    assert!(returned_shell.pages.chat.selected.borrow().is_none());
    // Each fresh shell starts at generation zero. One selection and one
    // uploaded read intentionally recreate the old reader's numeric generation.
    // Its scope epoch, rather than the current account tuple alone, differs.
    case.answer(
        "sessions.cloud_transcript",
        page(&[entry("new-account", "Fresh account A copy")], None),
    );
    open_in_chat(&case, &row(A));
    case.pump(|case| action_visible(case, UPLOADED_CHAT_ACTION));
    read_uploaded(&case);
    case.pump(|case| {
        body(case).contains(&"Fresh account A copy".to_string())
            && case.app.pending_callbacks() == 1
    });
    held.release();
    drain(&case);
    assert!(!body(&case).contains(&"Stale account A".to_string()));
    assert!(
        body(&case).contains(&"Fresh account A copy".to_string()),
        "the retired reader cannot invalidate a fresh reader with the same numeric generation"
    );
    assert!(!case
        .window_labels()
        .iter()
        .any(|label| label.contains(UPLOADED_CHAT_SCOPE_CHANGED)));
    assert_eq!(case.called("sessions.cloud_transcript").len(), 2);
    assert_no_policy_changes(&case);
}

fn uploaded_chat_retained_view_reconnect_keeps_expiry_sticky(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    let shell = case.app.shell().unwrap();
    let generation = case.app.with_state(|state| state.generation);
    let (held, answer) = Held::answer("Stale before reconnect");
    case.answer("sessions.cloud_transcript", answer);
    open_local(&case, A);
    read_uploaded(&case);
    held.wait(&case);
    // Exercise the real connection-event handler while the fake Core stays
    // private. Reconnect retains this shell but advances its connection epoch.
    case.app.on_connection(false, None);
    case.app.on_connection(true, None);
    assert!(Rc::ptr_eq(&shell, &case.app.shell().unwrap()));
    assert_ne!(case.app.with_state(|state| state.generation), generation);
    held.release();
    drain(&case);
    assert!(!body(&case).contains(&"Stale before reconnect".to_string()));
    assert!(case
        .window_labels()
        .iter()
        .any(|label| label.contains(UPLOADED_CHAT_SCOPE_CHANGED)));
    // Refresh of this retained row cannot silently rebind its expired copy.
    shell.pages.sessions.transcript.refresh.emit_clicked();
    drain(&case);
    read_uploaded(&case);
    drain(&case);
    assert_eq!(case.called("sessions.cloud_transcript").len(), 1);
    assert!(case
        .window_labels()
        .iter()
        .any(|label| label.contains(UPLOADED_CHAT_SCOPE_CHANGED)));
    assert_no_policy_changes(&case);
}

fn uploaded_chat_returning_local_resumes_normal_follow(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    case.answer(
        "sessions.transcript",
        page(&[entry("healthy", "Healthy local")], None),
    );
    open_local(&case, A);
    assert!(body(&case).contains(&"Healthy local".to_string()));
    assert!(!action_visible(&case, UPLOADED_CHAT_ACTION));
    assert!(case.called("sessions.cloud_transcript").is_empty());
    // A later local failure offers the choice without changing the default.
    case.answer(
        "sessions.transcript",
        fail(ErrorKind::Internal, "Local fixture temporarily unavailable"),
    );
    case.app
        .shell()
        .unwrap()
        .pages
        .sessions
        .transcript
        .refresh
        .emit_clicked();
    drain(&case);
    read_uploaded(&case);
    drain(&case);
    assert!(body(&case).contains(&"Uploaded fixture".to_string()));
    case.answer(
        "sessions.transcript",
        page(&[entry("restored", "Local restored")], None),
    );
    let reads_before_return = case.called("sessions.transcript").len();
    action(&case, UPLOADED_CHAT_LOCAL_ACTION).emit_clicked();
    drain(&case);
    assert!(body(&case).contains(&"Local restored".to_string()));
    assert!(!action_visible(&case, UPLOADED_CHAT_LOCAL_ACTION));
    // Observe the production follow timer, not a fixed sleep or a cloned read path.
    case.app.show_window();
    case.pump(|case| {
        case.called("sessions.transcript")
            .iter()
            .skip(reads_before_return)
            .any(|read| read["session_id"] == A && read["following"] == true)
    });
    assert_eq!(case.called("sessions.cloud_transcript").len(), 1);
    assert_no_policy_changes(&case);
}

pub(super) const TESTS: &[(&str, Test)] = &[
    (
        "uploaded_chat_error_and_empty_require_an_explicit_action",
        uploaded_chat_error_and_empty_require_an_explicit_action,
    ),
    (
        "uploaded_chat_opaque_pages_have_chronology_dedupe_and_provenance",
        uploaded_chat_opaque_pages_have_chronology_dedupe_and_provenance,
    ),
    (
        "uploaded_chat_selection_discards_a_held_response",
        uploaded_chat_selection_discards_a_held_response,
    ),
    (
        "uploaded_chat_refresh_discards_a_held_response",
        uploaded_chat_refresh_discards_a_held_response,
    ),
    (
        "uploaded_chat_account_roundtrip_expires_the_held_copy",
        uploaded_chat_account_roundtrip_expires_the_held_copy,
    ),
    (
        "uploaded_chat_retained_view_reconnect_keeps_expiry_sticky",
        uploaded_chat_retained_view_reconnect_keeps_expiry_sticky,
    ),
    (
        "uploaded_chat_returning_local_resumes_normal_follow",
        uploaded_chat_returning_local_resumes_normal_follow,
    ),
];
