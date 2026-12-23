//! Messaging enrollment must never mutate history upload policy.
use super::*;
use agent_relay_app::models::{ASIDE_OPEN_DETAIL, ASIDE_OPEN_TITLE};

const TITLE: &str = "Automatically connect sessions to Relay";

fn toggle(case: &Case) -> gtk::Switch {
    toggle_named(case, TITLE)
}

fn toggle_named(case: &Case, title: &str) -> gtk::Switch {
    let mut titles = Vec::new();
    walk(
        case.app.shell().unwrap().settings.column.upcast_ref(),
        &mut |widget| {
            if widget
                .downcast_ref::<gtk::Label>()
                .is_some_and(|label| label.text() == title)
            {
                titles.push(widget.clone());
            }
        },
    );
    assert_eq!(titles.len(), 1, "General exposes one {title}");
    let mut parent = titles.remove(0).parent();
    while let Some(row) = parent {
        let mut switches = Vec::new();
        walk(&row, &mut |widget| {
            if let Some(switch) = widget.downcast_ref::<gtk::Switch>() {
                switches.push(switch.clone());
            }
        });
        if switches.len() == 1 {
            return switches.remove(0);
        }
        parent = row.parent();
    }
    panic!("Enrollment row must contain its native switch")
}

fn uploads_unchanged(case: &Case) {
    for method in [
        "uploader.sharing.set",
        "uploader.sharing.preview",
        "uploader.sessions.include",
        "uploader.sessions.exclude",
        "uploader.sessions.delete",
    ] {
        assert!(case.called(method).is_empty(), "unexpected {method}");
    }
    assert_eq!(
        case.app.with_state(|state| state.sharing_mode()),
        Some(SharingMode::Selected)
    );
    assert!(case.desktop.asked.borrow().is_empty());
}

fn auto_connect_changes_only_enrollment_and_confirms_the_core_result(
    runtime: &tokio::runtime::Runtime,
) {
    let release = Arc::new(Notify::new());
    let case = Case::with(runtime, |core| {
        core.answer(
            "settings.set",
            Answer::with({
                let release = release.clone();
                move |_| {
                    let release = release.clone();
                    async move {
                        release.notified().await;
                        let mut result = settings();
                        result["auto_activate"] = json!(true);
                        Ok(check::<method::SettingsSet>(result))
                    }
                }
            }),
        );
    });
    case.sign_in();
    case.app.go(Page::Settings(Pane::General));
    assert!(!toggle(&case).is_active());
    toggle(&case).set_active(true);
    case.pump(|case| case.called("settings.set").len() == 1);
    assert_eq!(
        case.called("settings.set"),
        [json!({"auto_activate": true})]
    );
    case.pump(|case| {
        toggle(case).is_active()
            && case
                .app
                .with_state(|state| state.setting_pending("auto_activate"))
    });
    uploads_unchanged(&case);
    release.notify_one();
    case.pump(|case| {
        !case
            .app
            .with_state(|state| state.setting_pending("auto_activate"))
            && toggle(case).is_active()
    });
    assert!(case
        .app
        .with_state(|state| state.settings.as_ref().unwrap().auto_activate));
    assert_eq!(case.called("settings.set").len(), 1);
    uploads_unchanged(&case);
}

fn auto_connect_failed_write_restores_the_confirmed_value(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        let mut confirmed = settings();
        confirmed["auto_activate"] = json!(true);
        core.answer("settings.get", check::<method::SettingsGet>(confirmed));
        core.answer(
            "settings.set",
            Answer::fail(ErrorKind::Refused, "Could not save automatic connections."),
        );
    });
    case.sign_in();
    case.app.go(Page::Settings(Pane::General));
    assert!(toggle(&case).is_active());
    toggle(&case).set_active(false);
    case.pump(|case| {
        case.settings_labels()
            .contains(&"Could not save automatic connections.".to_string())
            && toggle(case).is_active()
    });
    assert_eq!(
        case.called("settings.set"),
        [json!({"auto_activate": false})]
    );
    assert!(!case
        .app
        .with_state(|state| state.setting_pending("auto_activate")));
    assert!(case
        .app
        .with_state(|state| state.settings.as_ref().unwrap().auto_activate));
    uploads_unchanged(&case);
}

fn auto_connect_detail_follows_the_core_marker(runtime: &tokio::runtime::Runtime) {
    for marker in [None, Some(true), Some(false)] {
        let case = Case::with(runtime, |core| {
            let mut status = uploader();
            if let Some(follows) = marker {
                status["auto_connect"] = json!({"follows_upload_policy": follows});
            }
            core.answer(
                "uploader.status",
                check::<agent_relay_desktop_core::contract::method::UploaderStatus>(status),
            );
        });
        case.sign_in();
        case.app.go(Page::Settings(Pane::General));
        let expected = match marker {
            None => "This core connects only sessions included by Upload policy.",
            Some(true) => {
                "Changing this setting makes automatic connections independent of Upload policy."
            }
            Some(false) => "Upload policy separately controls history sharing.",
        };
        case.pump(|case| {
            case.settings_labels()
                .iter()
                .any(|line| line.contains(expected))
        });
        assert!(case.called("settings.set").is_empty());
        uploads_unchanged(&case);
    }
}

/// The Mac's `testOpeningAsideIsHiddenOnAnOlderCoreAndSetsOnlyItsOwnKey`. On
/// Linux, where Aside has no browser, the row stays and gives the reason.
fn opening_aside_is_hidden_on_an_older_core_and_sets_only_its_own_key(
    runtime: &tokio::runtime::Runtime,
) {
    let unsupported = agent_relay_node::relay::aside::Platform::HERE.unsupported();
    for stored in [None, Some(false), Some(true)] {
        let case = Case::with(runtime, |core| {
            let mut values = settings();
            if let Some(opens) = stored {
                values["aside_open_to_deliver"] = json!(opens);
            }
            core.answer("settings.get", check::<method::SettingsGet>(values));
            core.answer(
                "settings.set",
                Answer::with(|params| async move {
                    let mut result = settings();
                    result["aside_open_to_deliver"] = params["aside_open_to_deliver"].clone();
                    Ok(check::<method::SettingsSet>(result))
                }),
            );
        });
        case.sign_in();
        case.app.go(Page::Settings(Pane::General));
        case.pump(|case| case.app.with_state(|state| state.settings.is_some()));
        case.settle();
        let shown = case.settings_labels();
        let Some(opens) = stored else {
            assert!(!shown.contains(&ASIDE_OPEN_TITLE.to_string()), "{shown:?}");
            continue;
        };
        let detail = unsupported.unwrap_or(ASIDE_OPEN_DETAIL);
        assert!(shown.contains(&detail.to_string()), "{shown:?}");
        let switch = toggle_named(&case, ASIDE_OPEN_TITLE);
        assert_eq!(switch.is_sensitive(), unsupported.is_none());
        assert_eq!(switch.is_active(), opens && unsupported.is_none());
        assert!(case.called("settings.set").is_empty());
        if unsupported.is_none() {
            switch.set_active(!opens);
            case.pump(|case| case.called("settings.set").len() == 1);
            assert_eq!(
                case.called("settings.set"),
                [json!({"aside_open_to_deliver": !opens})]
            );
            case.pump(|case| toggle_named(case, ASIDE_OPEN_TITLE).is_active() != opens);
        }
        uploads_unchanged(&case);
    }
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "opening_aside_is_hidden_on_an_older_core_and_sets_only_its_own_key",
        opening_aside_is_hidden_on_an_older_core_and_sets_only_its_own_key,
    ),
    (
        "auto_connect_detail_follows_the_core_marker",
        auto_connect_detail_follows_the_core_marker,
    ),
    (
        "auto_connect_changes_only_enrollment_and_confirms_the_core_result",
        auto_connect_changes_only_enrollment_and_confirms_the_core_result,
    ),
    (
        "auto_connect_failed_write_restores_the_confirmed_value",
        auto_connect_failed_write_restores_the_confirmed_value,
    ),
];
