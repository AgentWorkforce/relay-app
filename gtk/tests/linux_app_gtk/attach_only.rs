//! Attach-only mode uses real mounted startup controls without touching a service.
use super::*;

fn fixture(runtime: &tokio::runtime::Runtime) -> Case {
    Case::seeded_mode(
        runtime,
        |_| {},
        Arc::new(FakeService::default()),
        |prefs| {
            prefs.set_keeps_agents_connected_after_quit(false).unwrap();
        },
        true,
    )
}

fn drain(case: &Case) {
    case.pump(|case| case.app.pending_callbacks() == 0);
}

fn attach_only_skips_startup_reads_migration_and_changes(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    case.sign_in();
    drain(&case);
    case.app.load_settings();
    case.app.refresh_service();
    case.app.change_autostart(true);
    case.app.enable_service();
    case.app.change_keep_connected(true);
    drain(&case);
    assert!(case.called("login_item.status").is_empty());
    assert!(case.called("login_item.set").is_empty());
    assert!(case.service.calls.lock().unwrap().is_empty());
    let prefs = Preferences::load(case.prefs_path.clone());
    assert_ne!(
        prefs.get("unifiedStartup.v1").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert!(!prefs.keeps_agents_connected_after_quit());
    case.app.go(Page::Settings(Pane::General));
    drain(&case);
    assert!(labels(case.app.window())
        .iter()
        .any(|label| label.contains("Attach-only mode")));
    // Both startup switches are actually mounted and disabled.
    let mut switches = Vec::new();
    walk(case.app.window().upcast_ref(), &mut |widget| {
        if let Some(switch) = widget.downcast_ref::<gtk::Switch>() {
            switches.push(switch.clone());
        }
    });
    assert!(
        switches
            .iter()
            .filter(|switch| !switch.is_sensitive())
            .count()
            >= 2
    );
}

fn attach_only_quit_leaves_the_external_core_running(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    case.sign_in();
    drain(&case);
    case.app.quit();
    assert!(case.desktop.quit.get());
    assert!(case.desktop.asked.borrow().is_empty());
    case.app.shutdown();
    assert!(!case.core.is_stopped());
    assert!(case.service.calls.lock().unwrap().is_empty());
}

fn attach_only_retry_does_not_start_a_service(runtime: &tokio::runtime::Runtime) {
    let case = fixture(runtime);
    runtime.block_on(case.core.stop());
    case.pump(|case| {
        labels(case.app.window())
            .iter()
            .any(|label| label.contains("Attach-only mode could not reach"))
    });
    buttons(case.app.window(), "Try again")
        .first()
        .expect("retry")
        .emit_clicked();
    case.pump(|case| {
        labels(case.app.window())
            .iter()
            .any(|label| label.contains("Attach-only mode could not reach"))
    });
    assert!(!case.app.bridge().hosting());
    assert!(case.service.calls.lock().unwrap().is_empty());
}

pub(super) const TESTS: &[(&str, Test)] = &[
    (
        "attach_only_skips_startup_reads_migration_and_changes",
        attach_only_skips_startup_reads_migration_and_changes,
    ),
    (
        "attach_only_quit_leaves_the_external_core_running",
        attach_only_quit_leaves_the_external_core_running,
    ),
    (
        "attach_only_retry_does_not_start_a_service",
        attach_only_retry_does_not_start_a_service,
    ),
];
