//! Skip on Home (`ui/skip_panel.rs`): off, Home offers to turn it on and
//! reads nothing; on, Home is the person's direct messages with `skip` on
//! Agent Relay, read when Home opens and sent to as the person, and the
//! switch is in Settings › Messages. A send that may have arrived is kept,
//! never put back or sent again on its own. The Mac's `HomeConversation`,
//! `SkipPanelModel` and `SkipDirectTests` behave the same.

use super::*;
use agent_relay_app::models::{
    HOME_AWAITING_REPLY, HOME_DISMISS, HOME_HEADING, HOME_OFF, HOME_SEND_AGAIN, HOME_SUGGESTIONS,
    HOME_TURN_ON, HOME_UNCONFIRMED, SKIP_SETTING_TITLE,
};
use std::sync::{Arc, Mutex};

fn on(core: &FakeCore, enabled: bool) {
    core.answer(
        "skip_panel.state",
        json!({"enabled": enabled, "enabled_by_environment": false}),
    );
}

fn message(id: &str, mine: bool, text: &str) -> Value {
    json!({"id": id, "sender": if mine { "ada" } else { "skip" }, "sender_id": null,
        "sender_address": null, "text": text, "created_at": "2026-12-01T10:00:00Z",
        "thread_id": null, "mine": mine})
}

/// A conversation with Skip the fake core keeps: each send it takes is
/// listed by the next read, unless `fails` names an error to answer with.
struct Conversation {
    messages: Arc<Mutex<Vec<Value>>>,
    fails: Arc<Mutex<Option<ErrorKind>>>,
}

fn conversation(core: &FakeCore, first: Vec<Value>) -> Conversation {
    on(core, true);
    let messages = Arc::new(Mutex::new(first));
    let fails = Arc::new(Mutex::new(None));
    let listed = messages.clone();
    core.answer(
        "messages.history",
        Answer::with(move |_| {
            let listed = listed.clone();
            async move { Ok(json!({"identity": "ada", "messages": *listed.lock().unwrap()})) }
        }),
    );
    let (taken, failing) = (messages.clone(), fails.clone());
    core.answer(
        "messages.send",
        Answer::with(move |params: Value| {
            let (taken, failing) = (taken.clone(), failing.clone());
            async move {
                if let Some(kind) = *failing.lock().unwrap() {
                    return Err(RpcError::new(kind, "Not this time."));
                }
                let mut taken = taken.lock().unwrap();
                let id = format!("{}", 100 + taken.len());
                taken.push(message(
                    &id,
                    true,
                    params["text"].as_str().unwrap_or_default(),
                ));
                Ok(
                    json!({"message_id": id, "conversation_id": "c", "to": "skip",
                    "recipient": {"known": false, "agent": null, "message": null}}),
                )
            }
        }),
    );
    core.answer("messages.mark_read", json!({}));
    Conversation { messages, fails }
}

fn panel_labels(case: &Case) -> Vec<String> {
    labels(&case.app.shell().unwrap().skip.root)
}

fn says(case: &Case, line: &str) -> bool {
    panel_labels(case).iter().any(|label| label.contains(line))
}

/// Calling Skip needs a voice connection this app does not have: Home's
/// call button stays insensitive and says why, in the core's words.
fn the_skip_panel_says_why_it_cannot_call(runtime: &tokio::runtime::Runtime) {
    const REASON: &str =
        "Calling Skip isn't available on Linux yet: this app has no voice connection (WebRTC) here.";
    let case = Case::with(runtime, |core| {
        conversation(core, vec![]);
        core.answer(
            "skip_panel.voice_state",
            json!({"available": false, "reason": REASON}),
        );
    });
    case.sign_in_home();
    case.pump(|case| case.app.with_state(|state| state.skip.state.is_some()));
    let call = case.app.shell().unwrap().skip.call.clone().expect("a beta build has the call button");
    case.pump(|_| call.tooltip_text().as_deref() == Some(REASON));
    assert!(!call.is_sensitive());
    // Read with the panel's state, so as often as that is.
    assert!(!case.called("skip_panel.voice_state").is_empty());
}

fn send(case: &Case, text: &str) {
    let entry = case.app.shell().unwrap().skip.entry.clone();
    entry.set_text(text);
    entry.emit_activate();
}

/// Off, or with a core that has no Skip, Home offers to turn it on and
/// reads nothing.
fn the_skip_panel_is_hidden_until_turned_on(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| on(core, false));
    case.sign_in_home();
    case.pump(|case| case.app.with_state(|state| state.skip.state.is_some()));
    case.settle();
    assert_eq!(case.app.page(), Page::Home);
    let shell = case.app.shell().unwrap();
    assert!(panel_labels(&case).contains(&HOME_HEADING.to_string()));
    assert!(says(&case, HOME_OFF));
    assert_eq!(buttons(&shell.skip.root, HOME_TURN_ON).len(), 1);
    assert!(!shell.skip.entry.is_sensitive());
    let read_skip = |case: &Case| {
        case.called("messages.history")
            .iter()
            .any(|read| read["endpoint"] == "skip")
    };
    assert!(!read_skip(&case));
    assert!(case.called("skip_panel.ask").is_empty());
    case.app.go(Page::Settings(Pane::Relay));
    assert!(case
        .settings_labels()
        .contains(&SKIP_SETTING_TITLE.to_string()));
    case.settle();
    assert!(!read_skip(&case));
}

/// Home shows the person's conversation with `skip`, sends to it by name
/// as the person, and never asks Skip about the page.
fn home_is_the_persons_conversation_with_skip(runtime: &tokio::runtime::Runtime) {
    let mut held = None;
    let case = Case::with(runtime, |core| {
        held = Some(conversation(core, vec![]));
    });
    let held = held.unwrap();
    case.sign_in_home();
    // An empty conversation offers questions to start with; one goes into
    // the composer and nothing is sent until Send.
    let skip = case.app.shell().unwrap().skip.root.clone();
    case.pump(|_| buttons(&skip, HOME_SUGGESTIONS[0]).len() == 1);
    let reads = case.called("messages.history");
    assert_eq!(reads[0]["endpoint"], "skip", "{reads:?}");
    assert_eq!(
        reads[0]["expect"]["user_id"], "user_1",
        "read only as the person signed in"
    );
    buttons(&skip, HOME_SUGGESTIONS[0])[0].emit_clicked();
    let entry = case.app.shell().unwrap().skip.entry.clone();
    assert_eq!(entry.text(), HOME_SUGGESTIONS[0]);
    assert!(case.called("messages.send").is_empty());

    entry.set_text("");
    send(&case, "What needs me?");
    case.pump(|case| !case.called("messages.send").is_empty());
    let sent = &case.called("messages.send")[0];
    assert_eq!(
        (&sent["to"], &sent["address"], &sent["text"]),
        (&json!("skip"), &Value::Null, &json!("What needs me?"))
    );
    assert_eq!(
        sent["expect"]["user_id"], "user_1",
        "sent only as the person signed in"
    );
    assert_eq!(sent["expect"]["site_url"], "https://agentrelay.com");
    assert!(
        sent.get("voice_request_id").is_none(),
        "typed or dictated text is never a voice request"
    );
    assert!(entry.text().is_empty());
    case.pump(|case| says(case, HOME_AWAITING_REPLY));
    assert!(case
        .app
        .with_state(|state| state.skip_direct.outgoing.is_empty()));

    // Skip's reply comes in with the next read. With the window out of
    // sight it is not marked read: the phone keeps showing it unread.
    case.app.window().set_visible(false);
    held.messages
        .lock()
        .unwrap()
        .push(message("200", false, "Two sessions need you."));
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|case| says(case, "Two sessions need you."));
    case.settle();
    assert!(
        case.called("messages.mark_read").is_empty(),
        "nothing is marked read while the window is not in front"
    );
    assert!(!says(&case, HOME_AWAITING_REPLY));
    assert!(
        case.called("skip_panel.ask").is_empty(),
        "Home is never summarized"
    );
}

/// A refused send goes back to the composer; one that may have arrived
/// stays, marked as not confirmed, and is sent again only by hand.
fn a_lost_send_is_kept_and_never_sent_again_on_its_own(runtime: &tokio::runtime::Runtime) {
    let mut held = None;
    let case = Case::with(runtime, |core| {
        held = Some(conversation(core, vec![message("1", false, "Morning.")]));
    });
    let held = held.unwrap();
    case.sign_in_home();
    case.pump(|case| says(case, "Morning."));
    let skip = case.app.shell().unwrap().skip.root.clone();
    assert!(
        buttons(&skip, HOME_SUGGESTIONS[0]).is_empty(),
        "starting questions only before the first message"
    );
    let entry = case.app.shell().unwrap().skip.entry.clone();

    *held.fails.lock().unwrap() = Some(ErrorKind::RelaycastRefused);
    send(&case, "Refused");
    case.pump(|case| case.called("messages.send").len() == 1);
    case.pump(|_| entry.text() == "Refused");
    assert!(says(&case, "Not this time."));

    *held.fails.lock().unwrap() = Some(ErrorKind::RelaycastUnreachable);
    entry.set_text("");
    send(&case, "Lost");
    case.pump(|case| says(case, HOME_UNCONFIRMED));
    assert!(
        entry.text().is_empty(),
        "a send that may have arrived is not put back"
    );
    // The same words sent from another device are another message: they
    // do not settle the lost one.
    held.messages
        .lock()
        .unwrap()
        .push(message("300", true, "Lost"));
    let reads = case.called("messages.history").len();
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|case| case.called("messages.history").len() > reads);
    case.settle();
    assert_eq!(
        case.called("messages.send").len(),
        2,
        "never sent again on its own"
    );
    assert!(says(&case, HOME_UNCONFIRMED));

    entry.set_text("typed since");
    buttons(&skip, HOME_SEND_AGAIN)[0].emit_clicked();
    assert_eq!(
        entry.text(),
        "Lost typed since",
        "sending again loses neither"
    );
    assert!(!says(&case, HOME_UNCONFIRMED));
    assert_eq!(case.called("messages.send").len(), 2);

    // Dismissed, a lost send leaves the conversation and is not sent.
    entry.set_text("");
    send(&case, "Gone");
    case.pump(|case| says(case, HOME_UNCONFIRMED));
    buttons(&skip, HOME_DISMISS)[0].emit_clicked();
    assert!(!says(&case, HOME_UNCONFIRMED));
    assert!(entry.text().is_empty());
    assert_eq!(case.called("messages.send").len(), 3);
}

/// Another person or workspace never sees the last one's conversation,
/// nor what became of a send made for them.
fn the_skip_panel_starts_over_for_another_workspace(runtime: &tokio::runtime::Runtime) {
    let release = Arc::new(tokio::sync::Notify::new());
    let case = Case::with(runtime, |core| {
        conversation(core, vec![message("1", false, "Your last workspace.")]);
        let release = release.clone();
        core.answer(
            "messages.send",
            Answer::with(move |_| {
                let release = release.clone();
                async move {
                    release.notified().await;
                    Err(RpcError::new(
                        ErrorKind::RelaycastRefused,
                        "The last workspace's refusal.",
                    ))
                }
            }),
        );
    });
    case.sign_in_home();
    case.pump(|case| says(case, "Your last workspace."));
    send(&case, "Who is stuck?");
    case.pump(|case| case.app.with_state(|state| state.skip_direct.sending()));
    // The send carries the account it was made for: the core sends it as
    // that account or refuses it, never as the next one.
    case.pump(|case| !case.called("messages.send").is_empty());
    let held = &case.called("messages.send")[0];
    assert_eq!(
        held["expect"]["workspace_id"],
        "0f8fad5b-d9cb-469f-a165-70867728950e"
    );

    // The next workspace's conversation with Skip is empty.
    case.answer(
        "messages.history",
        json!({"identity": "ada", "messages": []}),
    );
    let mut next = workspace_snapshot();
    next["account"]["workspace_id"] = json!("another-workspace");
    case.set_state(next);
    case.pump(|case| {
        case.app.with_state(|state| {
            state.account().workspace_id.as_deref() == Some("another-workspace")
        })
    });
    let skip = case.app.shell().unwrap().skip.root.clone();
    case.pump(|_| buttons(&skip, HOME_SUGGESTIONS[0]).len() == 1);
    let reads = case.called("messages.history");
    assert_eq!(
        reads.last().unwrap()["expect"]["workspace_id"],
        "another-workspace",
        "the next workspace's conversation is read as it"
    );
    assert!(
        !says(&case, "Your last workspace."),
        "the last workspace's conversation is gone"
    );
    assert!(!says(&case, "Who is stuck?"));
    release.notify_one();
    case.settle();
    let entry = case.app.shell().unwrap().skip.entry.clone();
    assert!(
        entry.text().is_empty(),
        "the refusal never reaches the next workspace's composer"
    );
    assert!(!says(&case, "The last workspace's refusal."));
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "the_skip_panel_is_hidden_until_turned_on",
        the_skip_panel_is_hidden_until_turned_on,
    ),
    (
        "home_is_the_persons_conversation_with_skip",
        home_is_the_persons_conversation_with_skip,
    ),
    (
        "a_lost_send_is_kept_and_never_sent_again_on_its_own",
        a_lost_send_is_kept_and_never_sent_again_on_its_own,
    ),
    (
        "the_skip_panel_starts_over_for_another_workspace",
        the_skip_panel_starts_over_for_another_workspace,
    ),
    (
        "the_skip_panel_says_why_it_cannot_call",
        the_skip_panel_says_why_it_cannot_call,
    ),
];
