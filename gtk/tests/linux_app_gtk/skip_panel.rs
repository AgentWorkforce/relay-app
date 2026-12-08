//! Skip on Home (`ui/skip_panel.rs`): off, Home offers to turn it on and
//! asks nothing; on, it summarizes Home, answers questions and runs Skip's
//! navigation, and has its switch in Settings › Messages. The Mac's
//! `HomeConversation` and `SkipPanelModel` behave the same.

use super::*;
use agent_relay_app::models::{HOME_HEADING, HOME_OFF, HOME_TURN_ON, SKIP_SETTING_TITLE};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const SUMMARY: &str = "Two sessions; fix-ci looks stuck.";
const ANSWER: &str = "Searching for fix-ci.";

fn on(core: &FakeCore, enabled: bool) {
    core.answer(
        "skip_panel.state",
        json!({"enabled": enabled, "enabled_by_environment": false}),
    );
}

fn answers(core: &FakeCore) {
    on(core, true);
    core.answer(
        "skip_panel.ask",
        Answer::with(|params: Value| async move {
            let action = |kind: &str, extra: Value| {
                let mut action = json!({"kind": kind, "label": null, "session_id": null,
                    "query": null, "pane": null, "show": null, "layout": null});
                for (key, value) in extra.as_object().unwrap() {
                    action[key] = value.clone();
                }
                action
            };
            Ok(if params["question"].is_null() {
                json!({"message": SUMMARY, "suggestions": ["Why is fix-ci stuck?"],
                    "actions": [action("open_settings", json!({"pane": "relay"}))]})
            } else if params["question"] == "Open ghost" {
                json!({"message": "Opening it.", "suggestions": [],
                    "actions": [action("open_session", json!({"session_id": "ghost"}))]})
            } else {
                json!({"message": ANSWER, "suggestions": [],
                    "actions": [action("search_sessions", json!({"query": "fix-ci"}))]})
            })
        }),
    );
    core.answer(
        "skip_panel.set_enabled",
        json!({"enabled": false, "enabled_by_environment": false}),
    );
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
        answers(core);
        core.answer(
            "skip_panel.voice_state",
            json!({"available": false, "reason": REASON}),
        );
    });
    case.sign_in_home();
    case.pump(|case| case.app.with_state(|state| state.skip.state.is_some()));
    let call = case.app.shell().unwrap().skip.call.clone();
    case.pump(|_| call.tooltip_text().as_deref() == Some(REASON));
    assert!(!call.is_sensitive());
    // Read with the panel's state, so as often as that is.
    assert!(!case.called("skip_panel.voice_state").is_empty());
}

/// Off, or with a core that has no Skip, Home offers to turn it on and
/// asks nothing.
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
    assert!(case.called("skip_panel.ask").is_empty());
    // A Settings pane is never read to Skip.
    case.app.go(Page::Settings(Pane::Relay));
    case.settle();
    assert!(case.called("skip_panel.ask").is_empty());
}

fn the_skip_panel_summarizes_answers_and_navigates(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, answers);
    case.sign_in_home();
    assert_eq!(case.app.page(), Page::Home);

    // Home is summarized once it rests, with what Skip suggests asking.
    case.pump(|case| says(case, SUMMARY));
    let asked = case.called("skip_panel.ask");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["page"]["title"], "Home");
    assert!(asked[0]["question"].is_null());
    assert!(asked[0]["page"]["text"]
        .as_str()
        .unwrap()
        .starts_with("Home: the person's current work across their agents."));
    let skip = case.app.shell().unwrap().skip.root.clone();
    assert_eq!(buttons(&skip, "Why is fix-ci stuck?").len(), 1);

    // A question's actions run at once and are noted on Home.
    let entry = case.app.shell().unwrap().skip.entry.clone();
    entry.set_text("Find fix-ci");
    entry.emit_activate();
    case.pump(|case| case.app.page() == Page::Sessions);
    let question = case.called("skip_panel.ask").into_iter().find(|ask| !ask["question"].is_null());
    let question = question.expect("the question was asked");
    assert_eq!(question["question"], "Find fix-ci");
    assert_eq!(question["turns"][0]["role"], "assistant");
    assert!(case.app.with_state(|state| state.session_search == "fix-ci"));
    assert!(entry.text().is_empty());
    let done = case.app.with_state(|state| state.skip.threads["home"].done.clone());
    assert_eq!(done, ["Skip: Search sessions for “fix-ci”"]);

    // Only Home is read to Skip: Sessions and Settings never are.
    case.settle();
    assert_eq!(case.called("skip_panel.ask").len(), 2);
    case.app.go(Page::Settings(Pane::Relay));
    assert!(case.settings_labels().contains(&SKIP_SETTING_TITLE.to_string()));
    case.settle();
    assert_eq!(case.called("skip_panel.ask").len(), 2);

    // Back on Home, the conversation is still there, and a session Skip
    // names that is not here leaves the page as it is.
    case.app.go(Page::Home);
    assert!(says(&case, ANSWER));
    entry.set_text("Open ghost");
    entry.emit_activate();
    case.pump(|case| says(case, "Opening it."));
    assert_eq!(case.app.page(), Page::Home);
}

/// Another person or workspace never sees the last one's pages, nor an
/// answer the last one asked for, and the page is read again for them.
fn the_skip_panel_starts_over_for_another_workspace(runtime: &tokio::runtime::Runtime) {
    let summaries = Arc::new(AtomicUsize::new(0));
    let release = Arc::new(tokio::sync::Notify::new());
    let case = Case::with(runtime, |core| {
        on(core, true);
        let (summaries, release) = (summaries.clone(), release.clone());
        core.answer(
            "skip_panel.ask",
            Answer::with(move |params: Value| {
                let (summaries, release) = (summaries.clone(), release.clone());
                async move {
                    if params["question"].is_null() {
                        let n = summaries.fetch_add(1, Ordering::SeqCst) + 1;
                        return Ok(json!({"message": format!("Summary {n}"), "suggestions": [], "actions": []}));
                    }
                    release.notified().await;
                    Ok(json!({"message": "The last workspace's answer.", "suggestions": [], "actions": []}))
                }
            }),
        );
    });
    case.sign_in_home();
    case.pump(|case| says(case, "Summary 1"));
    let entry = case.app.shell().unwrap().skip.entry.clone();
    entry.set_text("Who is stuck?");
    entry.emit_activate();
    case.pump(|case| case.app.with_state(|state| state.skip.asking()));

    let mut next = workspace_snapshot();
    next["account"]["workspace_id"] = json!("another-workspace");
    case.set_state(next);
    case.pump(|case| {
        case.app
            .with_state(|state| state.account().workspace_id.as_deref() == Some("another-workspace"))
    });
    assert!(!says(&case, "Summary 1"), "the last workspace's summary is gone at once");
    assert!(!says(&case, "Who is stuck?"));
    case.pump(|case| says(case, "Summary 2"));
    release.notify_one();
    case.settle();
    assert!(!says(&case, "The last workspace's answer."));
    assert!(case.app.with_state(|state| state.skip.thread().is_some_and(|t| t.turns.is_empty())));
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "the_skip_panel_is_hidden_until_turned_on",
        the_skip_panel_is_hidden_until_turned_on,
    ),
    (
        "the_skip_panel_summarizes_answers_and_navigates",
        the_skip_panel_summarizes_answers_and_navigates,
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
