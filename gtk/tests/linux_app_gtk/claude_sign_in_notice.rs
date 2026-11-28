//! The Claude Code sign-in notification: one per episode, kept across a
//! relaunch, with the Mac's words and a button that runs Settings' sign-in.

use super::*;
use agent_relay_app::models::CLAUDE_SIGN_IN_NOTIFIED_KEY;
use agent_relay_desktop_core::contract::method::UploaderStatus;

pub const TESTS: &[(&str, Test)] = &[
    (
        "claude_code_sign_in_is_notified_once_per_episode",
        claude_code_sign_in_is_notified_once_per_episode,
    ),
    (
        "a_relaunch_during_a_claude_code_sign_in_episode_does_not_notify",
        a_relaunch_during_a_claude_code_sign_in_episode_does_not_notify,
    ),
    (
        "the_notification_actions_open_claude_and_sign_in",
        the_notification_actions_open_claude_and_sign_in,
    ),
];

const REFUSED: &str = "No claude command was found.";

fn health(sign_in: bool) -> Value {
    if sign_in {
        json!({"state": "needs_attention", "reason": "Claude Code is not signed in", "claude_code_sign_in": true})
    } else {
        json!({"state": "working", "last_success_ms": 1_800_000_000_000_i64})
    }
}

/// Answers `uploader.status` with `health` and has the app read it again.
fn report(case: &Case, health: Value) {
    let mut status = uploader();
    status["claude_cloud"] = health;
    case.answer("uploader.status", check::<UploaderStatus>(status));
    let before = case.called("uploader.status").len();
    case.emit("invalidated", json!({"what": "uploader"}));
    case.pump(|case| case.called("uploader.status").len() > before);
    case.settle();
}

fn notified_flag(case: &Case) -> Option<bool> {
    Preferences::load(case.prefs_path.clone())
        .get(CLAUDE_SIGN_IN_NOTIFIED_KEY)
        .and_then(Value::as_bool)
}

fn claude_code_sign_in_is_notified_once_per_episode(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    report(&case, health(true));
    case.pump(|case| !case.desktop.notices.borrow().is_empty());
    let notice = case.desktop.notices.borrow()[0].clone();
    assert_eq!(notice.title, "Claude Code cloud sessions stopped");
    assert_eq!(notice.body, "Sign in to Claude Code to resume them.");
    assert_eq!(notice.default_action, "claude-code-settings");
    assert_eq!(
        notice.button,
        Some(("Sign in".to_string(), "claude-code-sign-in".to_string()))
    );
    assert_eq!(notified_flag(&case), Some(true));

    // Every later refresh while the sign-in is still offered posts nothing.
    report(&case, health(true));
    assert_eq!(case.desktop.notices.borrow().len(), 1);

    // The episode ends; the next one notifies again.
    report(&case, health(false));
    assert_eq!(notified_flag(&case), Some(false));
    report(&case, health(true));
    case.pump(|case| case.desktop.notices.borrow().len() == 2);

    // Its button runs the same sign-in as Settings' button.
    case.app.claude_sign_in_notice_answered(true);
    case.pump(|case| !case.called("claude_cloud.sign_in").is_empty());
}

fn a_relaunch_during_a_claude_code_sign_in_episode_does_not_notify(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::seeded(
        runtime,
        |_| {},
        Arc::new(FakeService::default()),
        |prefs| {
            prefs
                .set(CLAUDE_SIGN_IN_NOTIFIED_KEY, Value::Bool(true))
                .unwrap();
        },
    );
    case.sign_in();
    report(&case, health(true));
    report(&case, health(true));
    assert!(case.desktop.notices.borrow().is_empty());
    assert_eq!(notified_flag(&case), Some(true));
}

/// Settings › Providers › Claude Code is showing.
fn on_claude(case: &Case) -> bool {
    case.app.page() == Page::Settings(Pane::Tools)
        && case.app.with_state(|state| {
            !state.tools.provider_overview && state.tools.provider_id.as_deref() == Some("claude")
        })
}

/// The notification's body and button run the actions the app installs on
/// its application: the body opens Claude Code's page, and the button signs
/// in, opening that page with the refusal when the core refuses.
fn the_notification_actions_open_claude_and_sign_in(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| tools::answers(core, true));
    case.answer("claude_cloud.sign_in", fail(ErrorKind::Refused, REFUSED));
    case.sign_in();
    let application = gtk::Application::new(
        Some("com.agentrelay.ClaudeSignInNoticeTest"),
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    application.register(gtk::gio::Cancellable::NONE).unwrap();
    case.app.window().set_application(Some(&application));
    case.app.install_claude_sign_in_actions(&application);
    case.app.go(Page::Settings(Pane::Tools));
    case.pump(|case| {
        case.app
            .with_state(|state| state.tools.report.is_some() && !state.tools.loading)
    });

    // A click on the notification itself.
    case.app.go(Page::Sessions);
    application.activate_action("claude-code-settings", None);
    case.pump(on_claude);
    assert!(case.called("claude_cloud.sign_in").is_empty());

    // Its Sign in button, refused: Claude Code's page shows why.
    case.app.go(Page::Sessions);
    application.activate_action("claude-code-sign-in", None);
    case.pump(|case| {
        on_claude(case)
            && case
                .app
                .with_state(|state| state.claude_folders_error.as_deref() == Some(REFUSED))
    });
    assert_eq!(case.called("claude_cloud.sign_in").len(), 1);
    // The refusal stays while the sign-in is offered and goes once it is not.
    report(&case, health(true));
    assert_eq!(
        case.app
            .with_state(|state| state.claude_folders_error.clone()),
        Some(REFUSED.to_string())
    );
    report(&case, health(false));
    assert!(case
        .app
        .with_state(|state| state.claude_folders_error.is_none()));
    report(&case, health(true));

    // Signed in: the refusal goes, and the window stays where it was.
    case.answer("claude_cloud.sign_in", json!({}));
    case.app.go(Page::Sessions);
    application.activate_action("claude-code-sign-in", None);
    case.pump(|case| {
        case.called("claude_cloud.sign_in").len() == 2
            && case
                .app
                .with_state(|state| state.claude_folders_error.is_none())
    });
    case.settle();
    assert_eq!(case.app.page(), Page::Sessions);
}
