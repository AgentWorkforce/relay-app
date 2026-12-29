//! Selected scope evidence stays on the visible page and its owner.
use super::skip_panel::{local, open, send};
use super::*;

fn picker(case: &Case) -> gtk::Box {
    let shell = case.app.shell().unwrap();
    shell.skip.entry.set_text("@");
    let tray = shell.skip.tray.clone();
    case.pump(|_| tray.is_visible());
    tray
}

fn context(case: &Case) -> String {
    case.pump(|case| !case.called("skip_panel.ask").is_empty());
    case.called("skip_panel.ask")[0]["page"]["text"]
        .as_str()
        .unwrap()
        .into()
}

fn time_scope_carries_visible_metadata_without_reading_more_history(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::with(runtime, |core| {
        local(core);
        // This UI case uses the real clock: give its visible sessions known
        // activity times. Undated activity is deliberately excluded by Time.
        let now = chrono::Utc::now().timestamp_millis();
        let mut listed = sessions();
        listed["sessions"][0]["first_activity_ms"] = json!(now);
        listed["sessions"][0]["last_activity_ms"] = json!(now);
        let mut old = upload_row(
            "codex",
            "old-fix",
            "Fix from an earlier week",
            "/w/api",
            true,
            "uploaded",
        );
        old["first_activity_ms"] = json!(now - 14 * 24 * 60 * 60 * 1000);
        old["last_activity_ms"] = old["first_activity_ms"].clone();
        listed["sessions"].as_array_mut().unwrap().extend([
            old,
            upload_row(
                "codex",
                "undated-fix",
                "Fix with no timestamp",
                "/w/api",
                true,
                "uploaded",
            ),
        ]);
        core.answer("uploader.sessions.list", listed);
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app.with_state(|state| {
            state.connected()
                && state.status.is_some()
                && state.sessions.len() == 4
                && state.local_sessions.len() == 3
        }) && case.app.skip_enabled()
    });
    case.settle();
    // Opening Sessions and the debounced search each refresh the legacy list.
    // Finish both before measuring whether the Time picker causes another read.
    let list_idle = |case: &Case| {
        case.app
            .with_state(|state| !state.refreshing_sessions && !state.stale_sessions)
    };
    case.app.go(Page::Sessions);
    case.pump(list_idle);
    let before_search = case.called("uploader.sessions.list").len();
    case.app.set_session_search("title:Fix");
    case.pump(|case| {
        case.called("uploader.sessions.list").len() > before_search && list_idle(case)
    });
    case.app.go(Page::Home);
    let reads = case.called("uploader.sessions.list").len();
    let popover = picker(&case);
    buttons(&popover, "Time")[0].emit_clicked();
    buttons(&popover, "This week")[0].emit_clicked();
    send(&case, "What changed?");
    let text = context(&case);
    assert!(
        text.contains("Requested time filter: This week") && text.contains("Fix login"),
        "{text}"
    );
    assert!(text.contains("updated_at=") && text.contains("created_at="));
    assert!(!text.contains("Docs") && !text.contains("API work"));
    assert!(
        !text.contains("Fix from an earlier week") && !text.contains("Fix with no timestamp"),
        "{text}"
    );
    assert_eq!(case.called("uploader.sessions.list").len(), reads);
}

fn home_reads_loaded_sessions_and_evidence_without_opening_the_table(runtime: &tokio::runtime::Runtime) {
    for indexed in [true, false] {
        let case = Case::with(runtime, |core| {
            local(core);
            if indexed {
                core.answer("skip_panel.evidence", json!({
                    "text": "Workspace session evidence: Fixed deployment.",
                    "references": [],
                    "matched": 1, "detailed": 1, "listed": 0,
                    "fallback": "Fixed deployment.", "build_ms": 1
                }));
            }
        });
        open(&case);
        case.pump(|case| case.app.with_state(|state| state.sessions.len() == 2 && state.local_sessions.len() == 3));
        send(&case, "What needs me?");
        let text = context(&case);
        if indexed {
            assert!(text.contains("Workspace session evidence: Fixed deployment."));
            assert_eq!(case.called("skip_panel.evidence").len(), 1);
        } else {
            assert!(text.contains("Session index and workspace history could not be read."));
            assert!(text.contains("Fix login") && text.contains("Docs") && text.contains("API work"));
        }
    }
}

fn roster_scope_includes_only_proven_visible_sessions(runtime: &tokio::runtime::Runtime) {
    for proven in [true, false] {
        let case = Case::with(runtime, local);
        open(&case);
        let mut person = roster_agent(
            "Person proof",
            "person@desk",
            "this_computer",
            "live",
            Value::Null,
            "owner-proof",
            true,
        );
        person["kind"] = json!("human");
        let mut agent = roster_agent(
            "Builder proof",
            "builder@desk",
            "this_computer",
            "live",
            Value::Null,
            if proven {
                "owner-proof"
            } else {
                "different-owner"
            },
            true,
        );
        agent["provider"] = json!("codex");
        agent["session_id"] = json!("one");
        let roster = serde_json::from_value(json!([person, agent])).unwrap();
        case.app.update_state(|state| state.roster = roster);
        let popover = picker(&case);
        buttons(&popover, "Person")[0].emit_clicked();
        buttons(&popover, "Person proof")[0].emit_clicked();
        send(&case, "What is this person doing?");
        let text = context(&case);
        assert_eq!(text.contains("Fix login"), proven);
        assert!(!text.contains("Docs"));
        if !proven {
            assert!(text.contains("No matching visible session evidence"));
        }
    }
}

fn unavailable_task_source_does_not_reuse_a_captured_summary(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    shell
        .skip
        .scopes
        .borrow_mut()
        .push(agent_relay_app::models::OrchestratorScope {
            kind: "Task".into(),
            title: "Old generated title".into(),
            reference: "work-group:expired".into(),
        });
    shell.skip.captured_context.borrow_mut().insert(
        "work-group:expired".into(),
        "Old generated private summary".into(),
    );
    send(&case, "Explain this task");
    let text = context(&case);
    assert!(text.contains("No current owner-qualified task evidence"));
    assert!(!text.contains("Old generated"));
}

fn retired_table_ask_draft_cannot_cross_workspace_owners(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    case.app.go(Page::Sessions);
    let shell = case.app.shell().unwrap();
    let mut fields = Vec::new();
    walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
        if let Some(entry) = widget.downcast_ref::<gtk::Entry>() {
            if entry.placeholder_text().as_deref() == Some("Ask the Orchestrator about these sessions…") {
                fields.push(entry.clone());
            }
        }
    });
    fields[0].set_text("Old private draft");
    let mut next = workspace_snapshot();
    next["account"]["workspace_id"] = json!("next-ask-owner");
    case.set_state(next);
    case.pump(|case| {
        case.app
            .with_state(|state| state.account().workspace_id.as_deref() == Some("next-ask-owner"))
            && case.app.skip_enabled()
    });
    fields[0].emit_activate();
    let current = case.app.shell().unwrap();
    assert!(current.skip.entry.text().is_empty());
    assert!(current.skip.scopes.borrow().is_empty());
    assert!(fields[0].text().is_empty());
    assert!(case.called("skip_panel.ask").is_empty());
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "home_reads_loaded_sessions_and_evidence_without_opening_the_table",
        home_reads_loaded_sessions_and_evidence_without_opening_the_table,
    ),
    (
        "time_scope_carries_visible_metadata_without_reading_more_history",
        time_scope_carries_visible_metadata_without_reading_more_history,
    ),
    (
        "roster_scope_includes_only_proven_visible_sessions",
        roster_scope_includes_only_proven_visible_sessions,
    ),
    (
        "unavailable_task_source_does_not_reuse_a_captured_summary",
        unavailable_task_source_does_not_reuse_a_captured_summary,
    ),
    (
        "retired_table_ask_draft_cannot_cross_workspace_owners",
        retired_table_ask_draft_cannot_cross_workspace_owners,
    ),
];
