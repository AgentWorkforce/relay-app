//! Messaging enrollment must never mutate history upload policy.
use super::*;

const TITLE: &str = "Automatically connect sessions to Relay";

fn toggle(case: &Case) -> gtk::Switch {
    let mut titles = Vec::new();
    walk(
        case.app.shell().unwrap().settings.column.upcast_ref(),
        &mut |widget| {
            if widget
                .downcast_ref::<gtk::Label>()
                .is_some_and(|label| label.text() == TITLE)
            {
                titles.push(widget.clone());
            }
        },
    );
    assert_eq!(titles.len(), 1, "General exposes one enrollment choice");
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
    case.app.go(Page::Settings(Pane::Sharing));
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
    case.app.go(Page::Settings(Pane::Sharing));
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

fn auto_connect_disclosure_tracks_the_background_service(runtime: &tokio::runtime::Runtime) {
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
        case.app.go(Page::Settings(Pane::Sharing));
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
        let labels = case.settings_labels();
        let warning = "On this background service, connecting a session to Relay can also upload its history.";
        assert_eq!(
            labels.iter().any(|line| line.contains(warning)),
            marker.is_none()
        );
        assert!(case.called("settings.set").is_empty());
        uploads_unchanged(&case);
    }
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "auto_connect_disclosure_tracks_the_background_service",
        auto_connect_disclosure_tracks_the_background_service,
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
