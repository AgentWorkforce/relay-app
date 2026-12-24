//! The Inbox (`ui/owner_inbox.rs`): the page lists what the core's
//! `owner_inbox.status` lists, most severe first and then oldest, filters by
//! kind, and shows the selected request beside the list. A decision waits
//! out the Undo window, then goes through `owner_inbox.answer` or
//! `owner_inbox.decide`, only for the request as it was shown. A
//! notification's link opens its item. Every item here is synthetic. The
//! Mac's `OwnerInboxTests` cover the same rules.

use super::*;
use agent_relay_app::models::{
    OwnerInboxTab,
    OWNER_INBOX_APPROVE, OWNER_INBOX_CHANGED, OWNER_INBOX_CHOICES_UNREADABLE, OWNER_INBOX_DENY, OWNER_INBOX_EXPIRED,
    OWNER_INBOX_LINK, OWNER_INBOX_QUESTIONS, OWNER_INBOX_SEE_IN_SESSION, OWNER_INBOX_SEND_SHORT,
    SESSION_REQUEST_ANSWER_IN_INBOX, SESSION_REQUEST_BACK, SESSION_REQUEST_DETAILS,
    SESSION_REQUEST_WAITING_ANSWER, SESSION_REQUEST_WAITING_APPROVAL,
    OWNER_INBOX_TITLE, OWNER_INBOX_UNDO, OWNER_INBOX_NO, OWNER_INBOX_SUBMIT, OWNER_INBOX_YES,
};
use std::sync::{Arc, Mutex};

const Q_NORMAL: &str = "huq_normal000001";
const Q_BLOCKING: &str = "huq_blocking0001";
const P_URGENT: &str = "apq_urgent000001";

fn item(id: &str, severity: &str, at: &str, requester: &str) -> Value {
    let question = id.starts_with("huq_");
    json!({
        "kind": if question { "question" } else { "approval" },
        "request_id": id,
        "severity": severity,
        "requester_name": requester,
        "requester_agent_id": null,
        "question": question.then_some("Which branch should I use?"),
        "actions": if question { json!([]) } else { json!([{"summary": "Push to the test branch"}]) },
        "note": null,
        "single_use": null,
        "created_at": at,
        "expires_at": null,
        "alerted": false,
    })
}

fn listing(items: &[Value], revision: u64) -> Value {
    check::<agent_relay_desktop_core::contract::method::OwnerInboxStatus>(json!({
        "signed_in": true,
        "count": items.len(),
        "items": items,
        "truncated": false,
        "revision": revision,
        "status": "ready",
        "notification_status": "ready",
        "withdrawn": [],
    }))
}

fn mixed() -> Vec<Value> {
    vec![
        item(Q_NORMAL, "normal", "2026-12-01T00:00:00Z", "normal-asker"),
        item(P_URGENT, "urgent", "2026-12-01T00:00:02Z", "urgent-asker"),
        item(
            Q_BLOCKING,
            "blocking",
            "2026-12-01T00:00:05Z",
            "blocking-asker",
        ),
    ]
}

/// A core whose inbox lists `items` until an answer or decision settles one.
fn inbox(core: &FakeCore, items: Vec<Value>) -> Arc<Mutex<Vec<Value>>> {
    let held = Arc::new(Mutex::new(items));
    let revision = Arc::new(Mutex::new(1u64));
    let (listed, at) = (held.clone(), revision.clone());
    core.answer(
        "owner_inbox.status",
        Answer::with(move |_| {
            let (listed, at) = (listed.clone(), at.clone());
            async move { Ok(listing(&listed.lock().unwrap(), *at.lock().unwrap())) }
        }),
    );
    let (taken, at) = (held.clone(), revision.clone());
    core.answer(
        "owner_inbox.answer",
        Answer::with(move |params: Value| {
            let (taken, at) = (taken.clone(), at.clone());
            async move { Ok(settle(&taken, &at, &params)) }
        }),
    );
    let (taken, at) = (held.clone(), revision);
    core.answer(
        "owner_inbox.decide",
        Answer::with(move |params: Value| {
            let (taken, at) = (taken.clone(), at.clone());
            async move {
                let state = settle(&taken, &at, &params);
                Ok(json!({"status": "approved", "approval_id": "apr_synthetic1", "state": state}))
            }
        }),
    );
    held
}

fn settle(items: &Mutex<Vec<Value>>, revision: &Mutex<u64>, params: &Value) -> Value {
    let mut items = items.lock().unwrap();
    items.retain(|item| item["request_id"] != params["request_id"]);
    let mut revision = revision.lock().unwrap();
    *revision += 1;
    listing(&items, *revision)
}

fn count(case: &Case) -> usize {
    case.app.with_state(|state| state.owner_inbox.count())
}

fn sidebar_labels(case: &Case) -> Vec<String> {
    let shell = case.app.shell().unwrap();
    labels(&buttons(&shell.sidebar_rows, OWNER_INBOX_TITLE)[0])
}

fn page_labels(case: &Case) -> Vec<String> {
    labels(&case.app.shell().unwrap().owner_inbox.root)
}

fn page_button(case: &Case, label: &str) -> gtk::Button {
    let root = case.app.shell().unwrap().owner_inbox.root.clone();
    buttons(&root, label)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("no {label} in {:?}", labels(&root)))
}

/// The requesters as the list shows them, in order.
fn askers(case: &Case) -> Vec<String> {
    labels(&case.app.shell().unwrap().owner_inbox.list)
        .into_iter()
        .filter(|label| label.ends_with("-asker"))
        .collect()
}

/// Shortens the Undo window so a decision goes within the test.
fn quick(case: &Case) {
    case.app
        .shell()
        .unwrap()
        .owner_inbox
        .undo_window
        .set(std::time::Duration::from_millis(50));
}

fn signed_in_with(
    runtime: &tokio::runtime::Runtime,
    items: Vec<Value>,
) -> (Case, Arc<Mutex<Vec<Value>>>) {
    let mut held = None;
    let case = Case::with(runtime, |core| held = Some(inbox(core, items)));
    case.sign_in_home();
    (case, held.unwrap())
}

/// The sidebar row is a plain place with no count; the page lists the core's
/// items most severe first, then oldest, selects the first, and the filter
/// shows one kind.
fn needs_your_input_counts_and_lists_by_severity_then_age(runtime: &tokio::runtime::Runtime) {
    let (case, _) = signed_in_with(runtime, mixed());
    case.pump(|case| count(case) == 3);
    assert_eq!(sidebar_labels(&case), [OWNER_INBOX_TITLE]);
    buttons(&case.app.shell().unwrap().sidebar_rows, OWNER_INBOX_TITLE)[0].emit_clicked();
    case.settle();
    assert_eq!(case.app.page(), Page::OwnerInbox);
    let shell = case.app.shell().unwrap();
    assert_eq!(
        shell.page_stack.visible_child_name().unwrap(),
        "owner-inbox"
    );
    assert!(!shell.header_title.get_visible(), "the Inbox's title bar has no title");
    assert_eq!(
        askers(&case),
        ["blocking-asker", "urgent-asker", "normal-asker"]
    );
    assert!(labels(&shell.owner_inbox.detail).contains(&"blocking-asker".to_string()));
    page_button(&case, OWNER_INBOX_QUESTIONS).emit_clicked();
    case.settle();
    assert_eq!(askers(&case), ["blocking-asker", "normal-asker"]);
    assert!(!page_labels(&case).contains(&"Push to the test branch".to_string()));
}

/// An answer goes to the core with the item's id and the item leaves; an
/// expired one says so, leaves, and the list is read again.
fn an_answer_is_sent_and_an_expired_item_says_so(runtime: &tokio::runtime::Runtime) {
    let (case, held) = signed_in_with(runtime, mixed());
    case.pump(|case| count(case) == 3);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);
    page_button(&case, "normal-asker").emit_clicked();
    assert!(page_labels(&case).contains(&"Which branch should I use?".to_string()));
    case.app
        .shell()
        .unwrap()
        .owner_inbox
        .set_answer_text("Use the test branch.");
    page_button(&case, OWNER_INBOX_SEND_SHORT).emit_clicked();
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(
        (&sent["request_id"], &sent["answer"]),
        (&json!(Q_NORMAL), &json!("Use the test branch."))
    );
    case.pump(|case| count(case) == 2);
    assert_eq!(askers(&case), ["blocking-asker", "urgent-asker"]);
    assert!(case
        .app
        .shell()
        .unwrap()
        .owner_inbox
        .answer_text()
        .is_empty());

    // The site says the next one expired.
    case.answer(
        "owner_inbox.answer",
        fail(
            ErrorKind::Conflict,
            agent_relay_desktop_core::owner_inbox::EXPIRED,
        ),
    );
    held.lock()
        .unwrap()
        .retain(|item| item["request_id"] != Q_BLOCKING);
    let reads = case.called("owner_inbox.status").len();
    page_button(&case, "blocking-asker").emit_clicked();
    case.app
        .shell()
        .unwrap()
        .owner_inbox
        .set_answer_text("Too late.");
    page_button(&case, OWNER_INBOX_SEND_SHORT).emit_clicked();
    case.pump(|case| page_labels(case).contains(&OWNER_INBOX_EXPIRED.to_string()));
    assert_eq!(askers(&case), ["urgent-asker"]);
    case.pump(|case| case.called("owner_inbox.status").len() > reads);
    assert_eq!(count(&case), 1);

    // An answer already given elsewhere (another conflict) just leaves.
    case.answer(
        "owner_inbox.decide",
        fail(ErrorKind::Conflict, "Someone already decided this."),
    );
    page_button(&case, "urgent-asker").emit_clicked();
    page_button(&case, OWNER_INBOX_APPROVE).emit_clicked();
    assert!(
        case.called("owner_inbox.decide").is_empty(),
        "Nothing is sent during the Undo window"
    );
    case.pump(|case| count(case) == 0);
    assert!(!page_labels(&case).contains(&OWNER_INBOX_EXPIRED.to_string()));
}

fn a_late_answer_keeps_the_next_questions_draft(runtime: &tokio::runtime::Runtime) {
    let (case, held) = signed_in_with(runtime, mixed());
    let release = Arc::new(tokio::sync::Notify::new());
    let wait = release.clone();
    let revision = Arc::new(Mutex::new(1));
    case.answer(
        "owner_inbox.answer",
        Answer::with(move |params: Value| {
            let (wait, held, revision) = (wait.clone(), held.clone(), revision.clone());
            async move {
                wait.notified().await;
                Ok(settle(&held, &revision, &params))
            }
        }),
    );
    case.pump(|case| count(case) == 3);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);
    let shell = case.app.shell().unwrap();
    page_button(&case, "normal-asker").emit_clicked();
    shell.owner_inbox.set_answer_text("The first answer");
    page_button(&case, OWNER_INBOX_SEND_SHORT).emit_clicked();
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());

    page_button(&case, "blocking-asker").emit_clicked();
    shell.owner_inbox.set_answer_text("The next draft");
    release.notify_one();
    case.pump(|case| count(case) == 2);
    assert_eq!(shell.owner_inbox.answer_text(), "The next draft");
}

/// Approve decides through the core after the Undo window; See it in the
/// session selects the agent's chat.
fn an_approval_is_decided_and_its_session_opens(runtime: &tokio::runtime::Runtime) {
    let mut items = mixed();
    items[0]["requester_name"] = json!("BoS");
    let (case, _) = signed_in_with(runtime, items);
    case.pump(|case| count(case) == 3);
    case.app.refresh_roster();
    case.pump(|case| {
        case.app
            .with_state(|state| state.roster.iter().any(|agent| agent.name == "bos"))
    });
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);
    page_button(&case, "urgent-asker").emit_clicked();
    assert!(page_labels(&case).contains(&"Push to the test branch".to_string()));
    page_button(&case, OWNER_INBOX_APPROVE).emit_clicked();
    assert!(
        case.called("owner_inbox.decide").is_empty(),
        "Nothing is sent during the Undo window"
    );
    case.pump(|case| !case.called("owner_inbox.decide").is_empty());
    let decided = &case.called("owner_inbox.decide")[0];
    assert_eq!(
        (&decided["request_id"], &decided["decision"]),
        (&json!(P_URGENT), &json!("approve"))
    );
    case.pump(|case| count(case) == 2);
    page_button(&case, "BoS").emit_clicked();
    page_button(&case, &format!("{OWNER_INBOX_SEE_IN_SESSION} \u{2197}")).emit_clicked();
    case.settle();
    assert_eq!(case.app.page(), Page::Chat);
    let shell = case.app.shell().unwrap();
    assert_eq!(
        shell.pages.chat.selected.borrow().as_deref(),
        Some("elsewhere:bos@cloud")
    );
}

/// A session shows the request waiting on you from it (Part B §2): the one
/// it was opened from with Back, Approve with Undo through the Inbox's
/// window, then the next one, which a question answers in the Inbox.
fn a_sessions_request_card_decides_and_leads_back(runtime: &tokio::runtime::Runtime) {
    let mut items = mixed();
    items[0]["requester_name"] = json!("BoS");
    let mut deploy = item("apq_bosdeploy01", "normal", "2026-12-01T00:00:01Z", "BoS");
    deploy["actions"] = json!([{"summary": "Deploy the preview"}]);
    items.push(deploy);
    let (case, _) = signed_in_with(runtime, items);
    case.pump(|case| count(case) == 4);
    case.app.refresh_roster();
    case.pump(|case| {
        case.app
            .with_state(|state| state.roster.iter().any(|agent| agent.name == "bos"))
    });
    case.app.go(Page::OwnerInbox);
    case.settle();
    page_button(&case, "Deploy the preview").emit_clicked();
    page_button(&case, &format!("{OWNER_INBOX_SEE_IN_SESSION} \u{2197}")).emit_clicked();
    case.settle();
    assert_eq!(case.app.page(), Page::Chat);
    let shell = case.app.shell().unwrap();
    let card = shell.pages.chat.request.clone();
    let shown = labels(&card);
    for expected in [SESSION_REQUEST_BACK, SESSION_REQUEST_WAITING_APPROVAL, "Deploy the preview", "+1 more in Inbox"] {
        assert!(shown.contains(&expected.to_string()), "{expected} in {shown:?}");
    }
    assert!(!shown.contains(&SESSION_REQUEST_DETAILS.to_string()), "Back replaces Details");
    buttons(&card, OWNER_INBOX_APPROVE)[0].emit_clicked();
    case.settle();
    assert!(labels(&card).contains(&"Approved".to_string()));
    assert!(case.called("owner_inbox.decide").is_empty(), "Nothing is sent during the Undo window");
    buttons(&card, OWNER_INBOX_UNDO)[0].emit_clicked();
    case.settle();
    assert!(labels(&card).contains(&"Deploy the preview".to_string()));
    quick(&case);
    buttons(&card, OWNER_INBOX_APPROVE)[0].emit_clicked();
    case.pump(|case| !case.called("owner_inbox.decide").is_empty());
    assert_eq!(case.called("owner_inbox.decide")[0]["request_id"], json!("apq_bosdeploy01"));
    case.pump(|case| count(case) == 3);
    case.pump(|_| labels(&card).contains(&SESSION_REQUEST_WAITING_ANSWER.to_string()));
    assert!(buttons(&card, OWNER_INBOX_APPROVE).is_empty(), "A question is answered in the Inbox");
    buttons(&card, SESSION_REQUEST_ANSWER_IN_INBOX)[0].emit_clicked();
    case.settle();
    assert_eq!(case.app.page(), Page::OwnerInbox);
    assert_eq!(
        case.app.with_state(|state| state.owner_inbox.selected()),
        Some(Q_NORMAL.to_string())
    );
}

/// A notification's click opens its item, through the Linux action and
/// through the link Windows' activation hands to `open-link`; a link to
/// anything else opens nothing here. Signing out clears the list.
fn a_notification_opens_its_item_and_sign_out_clears(runtime: &tokio::runtime::Runtime) {
    let (case, _) = signed_in_with(runtime, mixed());
    case.pump(|case| count(case) == 3);
    let application = gtk::Application::new(
        Some("com.agentrelay.OwnerInboxTest"),
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    application.register(gtk::gio::Cancellable::NONE).unwrap();
    case.app.window().set_application(Some(&application));
    case.app.install_actions(&application);
    let link = format!("{OWNER_INBOX_LINK}{P_URGENT}");
    application.activate_action("open-owner-inbox", Some(&link.to_variant()));
    case.settle();
    assert_eq!(case.app.page(), Page::OwnerInbox);
    assert_eq!(
        case.app
            .with_state(|state| state.owner_inbox.open().map(str::to_string))
            .as_deref(),
        Some(P_URGENT)
    );
    assert!(page_labels(&case).contains(&"Push to the test branch".to_string()));

    case.app.go(Page::Home);
    case.settle();
    application.activate_action(
        "open-link",
        Some(&format!("{OWNER_INBOX_LINK}{Q_NORMAL}").to_variant()),
    );
    case.settle();
    assert_eq!(case.app.page(), Page::OwnerInbox);
    assert_eq!(
        case.app
            .with_state(|state| state.owner_inbox.open().map(str::to_string))
            .as_deref(),
        Some(Q_NORMAL)
    );
    assert!(!case
        .app
        .open_owner_inbox_link(&format!("{OWNER_INBOX_LINK}../{Q_NORMAL}")));
    assert!(
        case.desktop.opened.borrow().is_empty(),
        "the link never reaches the browser"
    );
    case.app.window().set_application(None::<&gtk::Application>);

    case.set_state(fake_core::snapshot(json!({})));
    case.pump(|case| case.app.view() == Some(View::SignIn));
    assert_eq!(count(&case), 0);
    assert!(case
        .app
        .with_state(|state| state.owner_inbox.shown().is_empty()));
}

/// Undo sends nothing; a request whose actions changed during the window is
/// read again instead of decided, while notification bookkeeping alone
/// still lets the decision go.
fn undo_and_a_changed_request_send_nothing(runtime: &tokio::runtime::Runtime) {
    let mut approval = item(P_URGENT, "urgent", "2026-12-01T00:00:00Z", "urgent-asker");
    approval["actions"] = json!([{"summary":"Publish change", "command":"git push origin test", "conditions":{"head_sha":"0000000000000000000000000000000000000000"}}]);
    let (case, _) = signed_in_with(runtime, vec![approval.clone()]);
    case.pump(|case| count(case) == 1);
    case.app.go(Page::OwnerInbox);
    case.settle();
    let shell = case.app.shell().unwrap();
    shell
        .owner_inbox
        .undo_window
        .set(std::time::Duration::from_millis(300));

    page_button(&case, OWNER_INBOX_DENY).emit_clicked();
    assert!(askers(&case).is_empty(), "A held request leaves the list");
    page_button(&case, OWNER_INBOX_UNDO).emit_clicked();
    assert_eq!(askers(&case), ["urgent-asker"]);
    std::thread::sleep(std::time::Duration::from_millis(400));
    case.settle();
    assert!(case.called("owner_inbox.decide").is_empty(), "Undo sends nothing");

    page_button(&case, OWNER_INBOX_APPROVE).emit_clicked();
    let mut changed = approval.clone();
    changed["actions"][0]["command"] = json!("git push origin another");
    case.answer("owner_inbox.status", listing(&[changed.clone()], 2));
    case.app.refresh_owner_inbox();
    case.pump(|case| page_labels(case).contains(&OWNER_INBOX_CHANGED.to_string()));
    assert!(
        case.called("owner_inbox.decide").is_empty(),
        "Changed actions need a new decision"
    );
    assert_eq!(askers(&case), ["urgent-asker"]);

    page_button(&case, OWNER_INBOX_APPROVE).emit_clicked();
    changed["alerted"] = json!(true);
    case.answer("owner_inbox.status", listing(&[changed], 3));
    case.app.refresh_owner_inbox();
    case.pump(|case| !case.called("owner_inbox.decide").is_empty());
    assert_eq!(
        case.called("owner_inbox.decide")[0]["decision"],
        json!("approve"),
        "Delivery bookkeeping keeps the decision"
    );
}

fn a_late_listing_stays_discarded_and_a_restarted_revision_is_accepted(
    runtime: &tokio::runtime::Runtime,
) {
    let (case, _) = signed_in_with(runtime, mixed());
    case.pump(|case| count(case) == 3);
    case.app.go(Page::OwnerInbox);
    case.settle();
    let release = Arc::new(tokio::sync::Notify::new());
    let wait = release.clone();
    case.answer(
        "owner_inbox.status",
        Answer::with(move |_| {
            let wait = wait.clone();
            async move {
                wait.notified().await;
                Ok(listing(&mixed(), 1))
            }
        }),
    );
    let calls = case.called("owner_inbox.status").len();
    case.app.refresh_owner_inbox();
    case.pump(|case| case.called("owner_inbox.status").len() > calls);
    case.app.decide_owner_inbox(
        P_URGENT,
        agent_relay_desktop_core::contract::owner_inbox::OwnerInboxDecision::Approve,
    );
    case.pump(|case| count(case) == 2);
    // Only the already-started read is stale; any coalesced follow-up sees
    // the settled list and must not wait on the first read's latch.
    case.answer(
        "owner_inbox.status",
        listing(
            &mixed()
                .into_iter()
                .filter(|item| item["request_id"] != P_URGENT)
                .collect::<Vec<_>>(),
            2,
        ),
    );
    release.notify_one();
    case.settle();
    assert_eq!(
        count(&case),
        2,
        "The read begun before the decision cannot restore it"
    );
    assert!(case
        .app
        .with_state(|state| state.owner_inbox.item(P_URGENT).is_none()));
    // The same owner, shell and draft survive a new core's revision sequence.
    page_button(&case, "normal-asker").emit_clicked();
    let shell = case.app.shell().unwrap();
    shell
        .owner_inbox
        .set_answer_text("Keep this draft across reconnect");
    case.answer(
        "owner_inbox.status",
        listing(
            &[item(
                Q_NORMAL,
                "normal",
                "2026-12-01T00:00:00Z",
                "normal-asker",
            )],
            0,
        ),
    );
    case.app.refresh_owner_inbox();
    case.pump(|case| count(case) == 1);
    assert_eq!(
        shell.owner_inbox.answer_text(),
        "Keep this draft across reconnect"
    );
    assert_eq!(case.called("owner_inbox.decide").len(), 1);
}

/// With `PARITY_CAPTURE_DIR` set, saves the Inbox with a request selected.
fn capture_inbox_parity(runtime: &tokio::runtime::Runtime) {
    if std::env::var("PARITY_CAPTURE_DIR").is_err() {
        return;
    }
    let (case, _) = signed_in_with(runtime, mixed());
    case.pump(|case| count(case) == 3);
    buttons(&case.app.shell().unwrap().sidebar_rows, OWNER_INBOX_TITLE)[0].emit_clicked();
    case.settle();
    capture_parity(&case, "gtk-inbox");
}

fn tick_box(case: &Case, label: &str) -> gtk::CheckButton {
    let root = case.app.shell().unwrap().owner_inbox.root.clone();
    let mut found = None;
    walk(root.upcast_ref(), &mut |widget| {
        if let Some(check) = widget.downcast_ref::<gtk::CheckButton>() {
            if check.label().as_deref() == Some(label) {
                found = Some(check.clone());
            }
        }
    });
    found.unwrap_or_else(|| panic!("no tick box {label}"))
}

/// A question with ready answers is answered in one click: an exact yes/no
/// pair as Yes and No, several picks as tick boxes and Submit, each after
/// the Undo window. Its source shows under it. The core gets the choice
/// ids, never words.
fn ready_answers_are_sent_as_choice_ids(runtime: &tokio::runtime::Runtime) {
    let mut yes_no = item(Q_NORMAL, "urgent", "2026-12-01T00:00:00Z", "yes-asker");
    yes_no["choices"] = json!([{ "id": "yes", "label": "Ship it" }, { "id": "no", "label": "Hold" }]);
    yes_no["source"] = json!({ "harness": "codex", "session_id": "019b2f4e-77aa-4c1d" });
    let mut several = item(Q_BLOCKING, "normal", "2026-12-01T00:00:05Z", "pick-asker");
    several["choices"] = json!([
        { "id": "lint", "label": "Lint", "description": "Run the linters" },
        { "id": "test", "label": "Test" },
        { "id": "docs", "label": "Docs" },
    ]);
    several["multi_select"] = json!(true);
    let (case, _) = signed_in_with(runtime, vec![yes_no, several]);
    case.pump(|case| count(case) == 2);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);

    page_button(&case, "yes-asker").emit_clicked();
    assert!(page_labels(&case).contains(&"Agent reports: Codex · session 019b2f4e…".to_string()));
    assert!(buttons(&case.app.shell().unwrap().owner_inbox.root, OWNER_INBOX_SEND_SHORT).is_empty());
    page_button(&case, OWNER_INBOX_NO);
    page_button(&case, OWNER_INBOX_YES).emit_clicked();
    assert!(case.called("owner_inbox.answer").is_empty(), "Nothing is sent during the window");
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(sent["request_id"], json!(Q_NORMAL));
    assert_eq!(sent["choice_ids"], json!(["yes"]));
    assert!(sent["answer"].is_null());
    case.pump(|case| count(case) == 1);

    page_button(&case, "pick-asker").emit_clicked();
    assert!(page_labels(&case).contains(&"Run the linters".to_string()));
    assert!(!page_button(&case, OWNER_INBOX_SUBMIT).is_sensitive());
    // A tick updates Submit in place.
    tick_box(&case, "Docs").set_active(true);
    case.settle();
    tick_box(&case, "Lint").set_active(true);
    case.settle();
    assert!(page_button(&case, OWNER_INBOX_SUBMIT).is_sensitive());
    page_button(&case, OWNER_INBOX_SUBMIT).emit_clicked();
    case.pump(|case| case.called("owner_inbox.answer").len() == 2);
    let sent = &case.called("owner_inbox.answer")[1];
    assert_eq!(sent["request_id"], json!(Q_BLOCKING));
    assert_eq!(sent["choice_ids"], json!(["docs", "lint"]));
    case.pump(|case| count(case) == 0);
}

/// Ticks work on the first question shown before its row is clicked, and
/// words sent from the field beside ticks go with them, as Submit sends them.
fn ticks_on_the_first_row_go_with_words_sent_from_the_field(runtime: &tokio::runtime::Runtime) {
    let mut several = item(Q_BLOCKING, "normal", "2026-12-01T00:00:05Z", "pick-asker");
    several["choices"] = json!([
        { "id": "lint", "label": "Lint" },
        { "id": "test", "label": "Test" },
        { "id": "docs", "label": "Docs" },
    ]);
    several["multi_select"] = json!(true);
    several["allow_other"] = json!(true);
    let (case, _) = signed_in_with(runtime, vec![several]);
    case.pump(|case| count(case) == 1);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);

    // No row clicked: the detail shows the first one, and its ticks hold.
    tick_box(&case, "Docs").set_active(true);
    case.settle();
    assert!(tick_box(&case, "Docs").is_active());
    assert!(page_button(&case, OWNER_INBOX_SUBMIT).is_sensitive());
    case.app.shell().unwrap().owner_inbox.set_answer_text("  and the changelog ");
    page_button(&case, OWNER_INBOX_SEND_SHORT).emit_clicked();
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(sent["request_id"], json!(Q_BLOCKING));
    assert_eq!(sent["choice_ids"], json!(["docs"]));
    assert_eq!(sent["answer"], json!("and the changelog"));
}

/// Yes and No keep the agent's labels under them, and a question that also
/// takes words sends the typed answer alone, never with a choice.
fn yes_no_keeps_labels_and_other_sends_words_alone(runtime: &tokio::runtime::Runtime) {
    let mut asked = item(Q_NORMAL, "urgent", "2026-12-01T00:00:00Z", "label-asker");
    asked["choices"] = json!([
        { "id": "approve", "label": "Ship it", "description": "Deploys to staging" },
        { "id": "deny", "label": "Hold" },
    ]);
    asked["allow_other"] = json!(true);
    let (case, _) = signed_in_with(runtime, vec![asked]);
    case.pump(|case| count(case) == 1);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);

    page_button(&case, "label-asker").emit_clicked();
    let labels = page_labels(&case);
    assert!(labels.contains(&"Ship it \u{2014} Deploys to staging".to_string()), "{labels:?}");
    assert!(labels.contains(&"Hold".to_string()), "{labels:?}");
    page_button(&case, OWNER_INBOX_YES);
    page_button(&case, OWNER_INBOX_NO);
    case.app.shell().unwrap().owner_inbox.set_answer_text("Ship it after lunch");
    page_button(&case, OWNER_INBOX_SEND_SHORT).emit_clicked();
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(sent["answer"], json!("Ship it after lunch"));
    assert_eq!(sent["choice_ids"], json!([]));
}

/// The question shown first takes ticks before anyone selects its row, and
/// a tick keeps the page's own widgets. Words too long to send hold Submit
/// and Send back.
fn the_question_shown_first_takes_ticks_without_being_selected(runtime: &tokio::runtime::Runtime) {
    let mut several = item(Q_BLOCKING, "normal", "2026-12-01T00:00:05Z", "pick-asker");
    several["choices"] = json!([{ "id": "lint", "label": "Lint" }, { "id": "test", "label": "Test" }]);
    several["multi_select"] = json!(true);
    several["allow_other"] = json!(true);
    let (case, _) = signed_in_with(runtime, vec![several]);
    case.pump(|case| count(case) == 1);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);

    let submit = page_button(&case, OWNER_INBOX_SUBMIT);
    let send = page_button(&case, OWNER_INBOX_SEND_SHORT);
    assert!(!submit.is_sensitive() && !send.is_sensitive());
    let lint = tick_box(&case, "Lint");
    lint.set_active(true);
    case.settle();
    assert!(lint.is_active() && lint.root().is_some(), "The tick stays, on the same widget");
    assert!(submit.is_sensitive() && !send.is_sensitive());

    let page = |case: &Case| case.app.shell().unwrap();
    page(&case).owner_inbox.set_answer_text(&"x".repeat(4001));
    assert!(!submit.is_sensitive() && !send.is_sensitive());
    submit.emit_clicked();
    case.settle();
    assert!(case.called("owner_inbox.answer").is_empty(), "The words are not left out unsaid");
    assert_eq!(page(&case).owner_inbox.answer_text().len(), 4001);

    page(&case).owner_inbox.set_answer_text("only after QA");
    assert!(submit.is_sensitive() && send.is_sensitive());
    submit.emit_clicked();
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(sent["choice_ids"], json!(["lint"]));
    assert_eq!(sent["answer"], json!("only after QA"));
}

/// Ticks do not come back unseen: leaving the question, by a tab, by the tab
/// already shown or by a search that hides it, clears them on screen and in
/// what Submit sends.
fn ticks_left_behind_are_cleared_and_never_sent(runtime: &tokio::runtime::Runtime) {
    let ask = |id: &str, created: &str, name: &str| {
        let mut asked = item(id, "normal", created, name);
        asked["choices"] = json!([{ "id": "a", "label": "A" }, { "id": "b", "label": "B" }]);
        asked["multi_select"] = json!(true);
        asked
    };
    let (case, _) = signed_in_with(
        runtime,
        vec![
            ask(Q_BLOCKING, "2026-12-01T00:00:00Z", "first-asker"),
            ask(Q_NORMAL, "2026-12-01T00:00:05Z", "second-asker"),
        ],
    );
    case.pump(|case| count(case) == 2);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);
    let submit_on = |case: &Case| page_button(case, OWNER_INBOX_SUBMIT).is_sensitive();
    let tick = |case: &Case, label: &str| {
        tick_box(case, label).set_active(true);
        case.settle();
        assert!(tick_box(case, label).is_active() && submit_on(case));
    };
    let untouched = |case: &Case| {
        case.settle();
        assert!(!tick_box(case, "A").is_active() && !tick_box(case, "B").is_active());
        assert!(!submit_on(case));
    };

    // Done and back.
    tick(&case, "A");
    case.app.set_owner_inbox_tab(OwnerInboxTab::Done);
    case.app.set_owner_inbox_tab(OwnerInboxTab::Waiting);
    untouched(&case);
    // The tab already shown.
    tick(&case, "A");
    case.app.set_owner_inbox_tab(OwnerInboxTab::Waiting);
    untouched(&case);
    // A search shows the other question, with the same choice ids.
    tick(&case, "A");
    case.app.set_owner_inbox_search("second-asker");
    untouched(&case);
    // Its first tick keeps the page's own widgets the next time the page is
    // drawn (here by a click on its row), so no scroll or focus is lost.
    let shown = tick_box(&case, "B");
    tick(&case, "B");
    case.app.select_owner_inbox_item(Q_NORMAL);
    case.settle();
    assert!(shown.is_active() && shown.root().is_some(), "The tick redrew the question");
    case.app.set_owner_inbox_search("");
    case.settle();

    // What is on screen is what goes out.
    assert!(!tick_box(&case, "A").is_active() && tick_box(&case, "B").is_active());
    page_button(&case, OWNER_INBOX_SUBMIT).emit_clicked();
    case.pump(|case| !case.called("owner_inbox.answer").is_empty());
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(sent["request_id"], json!(Q_NORMAL));
    assert_eq!(sent["choice_ids"], json!(["b"]));
}

/// A question whose choices the core could not read says so and takes no
/// words, which the site would refuse.
fn unreadable_choices_say_so_and_take_no_words(runtime: &tokio::runtime::Runtime) {
    let mut asked = item(Q_NORMAL, "normal", "2026-12-01T00:00:00Z", "odd-asker");
    asked["choices_unreadable"] = json!(true);
    let (case, _) = signed_in_with(runtime, vec![asked]);
    case.pump(|case| count(case) == 1);
    case.app.go(Page::OwnerInbox);
    case.settle();
    quick(&case);
    let shell = case.app.shell().unwrap();
    assert!(page_labels(&case).contains(&OWNER_INBOX_CHOICES_UNREADABLE.to_string()));
    assert!(buttons(&shell.owner_inbox.root, OWNER_INBOX_SEND_SHORT).is_empty());
    shell.owner_inbox.set_answer_text("yes");
    case.app.hold_owner_inbox_answer(Q_NORMAL);
    assert_eq!(askers(&case), ["odd-asker"], "Nothing is held to be sent");
}

/// Undo and a refusal both bring the question back with the words typed and
/// its boxes unticked, on screen and in what Submit sends.
fn undo_and_a_refusal_bring_back_the_words_and_no_ticks(runtime: &tokio::runtime::Runtime) {
    let mut several = item(Q_BLOCKING, "normal", "2026-12-01T00:00:05Z", "pick-asker");
    several["choices"] = json!([{ "id": "lint", "label": "Lint" }, { "id": "docs", "label": "Docs" }]);
    several["multi_select"] = json!(true);
    several["allow_other"] = json!(true);
    let (case, _) = signed_in_with(runtime, vec![several]);
    case.pump(|case| count(case) == 1);
    case.app.go(Page::OwnerInbox);
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.owner_inbox;
    page.undo_window.set(std::time::Duration::from_millis(300));
    let submit = |case: &Case, label: &str| {
        tick_box(case, label).set_active(true);
        case.settle();
        page_button(case, OWNER_INBOX_SUBMIT).emit_clicked();
        assert_eq!(case.app.shell().unwrap().owner_inbox.answer_text(), "");
    };
    let back_unticked = |case: &Case| {
        assert_eq!(askers(case), ["pick-asker"]);
        assert_eq!(case.app.shell().unwrap().owner_inbox.answer_text(), "only after QA");
        assert!(!tick_box(case, "Lint").is_active() && !tick_box(case, "Docs").is_active());
        assert!(!page_button(case, OWNER_INBOX_SUBMIT).is_sensitive(), "Nothing is ticked");
        assert!(page_button(case, OWNER_INBOX_SEND_SHORT).is_sensitive());
    };

    page.set_answer_text("only after QA");
    submit(&case, "Lint");
    page_button(&case, OWNER_INBOX_UNDO).emit_clicked();
    case.settle();
    back_unticked(&case);
    std::thread::sleep(std::time::Duration::from_millis(400));
    case.settle();
    assert!(case.called("owner_inbox.answer").is_empty(), "Undo sends nothing");

    quick(&case);
    case.answer(
        "owner_inbox.answer",
        fail(ErrorKind::CloudRefused, "The workspace refused this answer."),
    );
    submit(&case, "Docs");
    case.pump(|case| page_labels(case).contains(&"The workspace refused this answer.".to_string()));
    let sent = &case.called("owner_inbox.answer")[0];
    assert_eq!(sent["choice_ids"], json!(["docs"]), "The tick taken back is not sent");
    assert_eq!(sent["answer"], json!("only after QA"));
    back_unticked(&case);

    // Sent again, it is what is on screen now.
    submit(&case, "Lint");
    case.pump(|case| case.called("owner_inbox.answer").len() == 2);
    let sent = &case.called("owner_inbox.answer")[1];
    assert_eq!(sent["choice_ids"], json!(["lint"]));
    assert_eq!(sent["answer"], json!("only after QA"));
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "undo_and_a_refusal_bring_back_the_words_and_no_ticks",
        undo_and_a_refusal_bring_back_the_words_and_no_ticks,
    ),
    (
        "unreadable_choices_say_so_and_take_no_words",
        unreadable_choices_say_so_and_take_no_words,
    ),
    (
        "ticks_left_behind_are_cleared_and_never_sent",
        ticks_left_behind_are_cleared_and_never_sent,
    ),
    (
        "the_question_shown_first_takes_ticks_without_being_selected",
        the_question_shown_first_takes_ticks_without_being_selected,
    ),
    ("capture_inbox_parity", capture_inbox_parity),
    (
        "ready_answers_are_sent_as_choice_ids",
        ready_answers_are_sent_as_choice_ids,
    ),
    (
        "ticks_on_the_first_row_go_with_words_sent_from_the_field",
        ticks_on_the_first_row_go_with_words_sent_from_the_field,
    ),
    (
        "yes_no_keeps_labels_and_other_sends_words_alone",
        yes_no_keeps_labels_and_other_sends_words_alone,
    ),
    (
        "a_late_listing_stays_discarded_and_a_restarted_revision_is_accepted",
        a_late_listing_stays_discarded_and_a_restarted_revision_is_accepted,
    ),
    (
        "undo_and_a_changed_request_send_nothing",
        undo_and_a_changed_request_send_nothing,
    ),
    (
        "needs_your_input_counts_and_lists_by_severity_then_age",
        needs_your_input_counts_and_lists_by_severity_then_age,
    ),
    (
        "an_answer_is_sent_and_an_expired_item_says_so",
        an_answer_is_sent_and_an_expired_item_says_so,
    ),
    (
        "a_late_answer_keeps_the_next_questions_draft",
        a_late_answer_keeps_the_next_questions_draft,
    ),
    (
        "an_approval_is_decided_and_its_session_opens",
        an_approval_is_decided_and_its_session_opens,
    ),
    (
        "a_sessions_request_card_decides_and_leads_back",
        a_sessions_request_card_decides_and_leads_back,
    ),
    (
        "a_notification_opens_its_item_and_sign_out_clears",
        a_notification_opens_its_item_and_sign_out_clears,
    ),
];
