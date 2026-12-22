//! Local-provider assistant: unavailable and legacy cores expose no entry;
//! available cores answer through local ask RPCs and never message Skip.
use super::*;
use agent_relay_app::models::{OrchestratorScope, SIDEBAR_HOME, SKIP_SETTING_TITLE};

pub(super) fn local(core: &FakeCore) {
    core.answer("skip_panel.state", json!({"enabled":true,"enabled_by_environment":false,"available":true,"backend":"local_provider","provider":"codex"}));
    core.answer(
        "skip_panel.ask",
        json!({"message":"Two sessions need you.","suggestions":[],"actions":[]}),
    );
}
pub(super) fn open(case: &Case) {
    case.sign_in_home();
    case.pump(|case| case.app.skip_enabled());
    case.app.go(Page::Home);
    case.settle();
}
pub(super) fn send(case: &Case, text: &str) {
    let entry = case.app.shell().unwrap().skip.entry.clone();
    entry.set_text(text);
    entry.emit_activate();
}
fn says(case: &Case, text: &str) -> bool {
    labels(&case.app.shell().unwrap().skip.root)
        .iter()
        .any(|line| line.contains(text))
}
fn no_skip_messages(case: &Case) {
    assert!(!case
        .called("messages.history")
        .iter()
        .any(|params| params["endpoint"] == "skip"));
    assert!(!case
        .called("messages.send")
        .iter()
        .any(|params| params["to"] == "skip"));
    assert!(case.called("skip_panel.voice_start").is_empty());
    assert!(case.called("skip_panel.voice_state").is_empty());
}
fn legacy_or_unavailable_provider_hides_every_assistant_entry(runtime: &tokio::runtime::Runtime) {
    for state in [
        json!({"enabled":true,"enabled_by_environment":false}),
        json!({"enabled":true,"enabled_by_environment":false,"available":true,"backend":"cloud","provider":"codex"}),
        json!({"enabled":true,"enabled_by_environment":false,"available":false,"backend":"local_provider","provider":"claude"}),
    ] {
        let case = Case::with(runtime, |core| {
            core.answer("skip_panel.state", state);
        });
        case.sign_in_home();
        case.pump(|case| case.app.with_state(|state| state.skip.state.is_some()));
        case.app.go(Page::Home);
        assert_eq!(case.app.page(), Page::Sessions);
        let shell = case.app.shell().unwrap();
        assert!(!shell.skip.root.is_visible());
        assert!(buttons(&shell.sidebar, SIDEBAR_HOME).is_empty());
        case.app.go(Page::Settings(Pane::Relay));
        assert!(!case
            .settings_labels()
            .contains(&SKIP_SETTING_TITLE.to_string()));
        no_skip_messages(&case);
        assert!(case.called("skip_panel.ask").is_empty());
    }
}
fn skip_home_shortcuts_keep_thread_and_draft(runtime: &tokio::runtime::Runtime) {
    fn find(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
        if let Some(button) = root.downcast_ref::<gtk::Button>() {
            if button.label().as_deref() == Some(label) || labels(button).iter().any(|l| l == label)
            {
                return Some(button.clone());
            }
        }
        let mut child = root.first_child();
        while let Some(widget) = child {
            if let Some(found) = find(&widget, label) {
                return Some(found);
            }
            child = widget.next_sibling();
        }
        None
    }
    let case = Case::with(runtime, |core| {
        local(core);
        core.answer(
            "skip_panel.ask",
            json!({"message":"Today's summary","suggestions":["What next?"],"actions":[]}),
        );
    });
    open(&case);
    let shell = case.app.shell().unwrap();
    let button = |label: &str| find(shell.skip.root.upcast_ref(), label).unwrap();
    // Before anything is asked, Suggestions sit under the composer.
    let root = shell.skip.root.clone();
    let position = |widget: &gtk::Widget| {
        let mut index = 0;
        let mut child = root.first_child();
        while let Some(current) = child {
            if &current == widget {
                return index;
            }
            index += 1;
            child = current.next_sibling();
        }
        usize::MAX
    };
    assert!(shell.skip.suggestions.is_visible());
    assert!(
        position(shell.skip.suggestions.upcast_ref()) > position(shell.skip.composer.upcast_ref()),
        "Suggestions at {}, composer at {}, heading shown: {}",
        position(shell.skip.suggestions.upcast_ref()),
        position(shell.skip.composer.upcast_ref()),
        case.app.with_state(|state| state.skip.thread().map_or(0, |t| t.turns.len()))
    );
    // The + menu opens over Suggestions with its five kinds, and closes.
    shell.skip.plus.emit_clicked();
    assert!(shell.skip.tray.is_visible());
    assert!(!shell.skip.suggestions.is_visible());
    let tray = labels(&shell.skip.tray);
    for kind in ["Ask about", "Task", "Person", "Agent", "Session", "Time"] {
        assert!(tray.contains(&kind.to_string()), "{kind}");
    }
    assert!(tray.contains(&"One task and its agents".to_string()));
    button("Time").emit_clicked();
    button("This week").emit_clicked();
    assert!(!shell.skip.tray.is_visible());
    assert!(shell.skip.suggestions.is_visible());
    assert_eq!(shell.skip.scopes.borrow()[0].reference, "[Time: This week]");
    shell.skip.scopes.borrow_mut().clear();
    // Spend is not offered: Skip is given no cost data.
    assert!(find(
        shell.skip.root.upcast_ref(),
        "What did the agents cost this week?"
    )
    .is_none());
    shell.skip.entry.set_text("Unsent");
    assert!(!button("What did my agents finish today?").is_sensitive());
    shell.skip.entry.set_text("");
    button("What did my agents finish today?").emit_clicked();
    case.pump(|c| says(c, "Today's summary"));
    assert_eq!(
        case.called("skip_panel.ask")[0]["question"],
        "What did my agents finish today?"
    );
    button("Open Inbox").emit_clicked();
    assert_eq!(case.app.page(), Page::OwnerInbox);
    case.app.go(Page::Home);
    case.settle();
    assert!(says(&case, "Today's summary"));
    button("What next?").emit_clicked();
    case.pump(|c| c.called("skip_panel.ask").len() == 2);
    assert_eq!(case.called("skip_panel.ask")[1]["question"], "What next?");
    no_skip_messages(&case);
}

fn open_agent_from_skip(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    let row: agent_relay_app::models::LocalSessionRow = serde_json::from_value(json!({
        "upload":{"source":"codex","session_id":"one","title":"You are license-busl-rollout-4, spawned by emgrok",
        "is_agent":false,"included":false,"status":"not_shared"},"relay":null
    })).unwrap();
    case.app
        .update_state(|state| state.sessions.push(row.upload.clone().unwrap()));
    shell.skip.scopes.borrow_mut().push(OrchestratorScope {
        kind: "Sessions".into(),
        title: "All sessions".into(),
        reference: "all".into(),
    });
    let command = "open the agent license-busl-rollout-4";
    send(&case, command);
    assert_eq!(case.app.page(), Page::Home);
    assert_eq!(shell.skip.entry.text(), command);
    shell
        .skip
        .captured_session_keys
        .borrow_mut()
        .insert("all".into(), vec![row.key()]);
    send(&case, command);
    assert_eq!(case.app.page(), Page::Chat);
    assert!(shell.skip.entry.text().is_empty());
    assert!(case.called("skip_panel.ask").is_empty());
    no_skip_messages(&case);
}

fn local_question_uses_provider_rpc_and_keeps_context(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    shell.skip.scopes.borrow_mut().push(OrchestratorScope {
        kind: "Session".into(),
        title: "Fix login".into(),
        reference: "codex:one".into(),
    });
    send(&case, "What needs me?");
    case.pump(|case| says(case, "Two sessions need you."));
    let asked = &case.called("skip_panel.ask")[0];
    assert!(asked["page"]["text"]
        .as_str()
        .unwrap()
        .contains("codex:one"));
    assert!(asked["question"]
        .as_str()
        .unwrap()
        .ends_with("What needs me?"));
    assert_eq!(asked["spoken"], false);
    assert!(shell.skip.entry.text().is_empty());
    assert!(says(&case, "Session · Fix login"));
    assert!(says(&case, "Using Codex on this computer"));
    assert!(!says(&case, "Suggestions"));
    no_skip_messages(&case);
}
fn failed_local_question_restores_draft_without_retry(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        local(core);
        core.answer(
            "skip_panel.ask",
            Answer::fail(ErrorKind::Refused, "Sign in to Codex."),
        );
    });
    open(&case);
    let shell = case.app.shell().unwrap();
    shell.skip.scopes.borrow_mut().push(OrchestratorScope {
        kind: "Session".into(),
        title: "Fix login".into(),
        reference: "codex:one".into(),
    });
    send(&case, "Why?");
    case.pump(|_| shell.skip.entry.text() == "Why?");
    assert_eq!(shell.skip.scopes.borrow().len(), 1);
    assert!(says(&case, "Sign in to Codex."));
    case.settle();
    assert_eq!(case.called("skip_panel.ask").len(), 1);
    no_skip_messages(&case);
}
fn local_answer_from_previous_workspace_is_discarded(runtime: &tokio::runtime::Runtime) {
    let release = Arc::new(Notify::new());
    let case = Case::with(runtime, |core| {
        local(core);
        let release = release.clone();
        core.answer(
            "skip_panel.ask",
            Answer::with(move |_| {
                let release = release.clone();
                async move {
                    release.notified().await;
                    Ok(json!({"message":"Old private answer","suggestions":[],"actions":[]}))
                }
            }),
        );
    });
    open(&case);
    send(&case, "Old private question");
    case.pump(|case| case.called("skip_panel.ask").len() == 1);
    let mut next = workspace_snapshot();
    next["account"]["workspace_id"] = json!("another-workspace");
    case.set_state(next);
    case.pump(|case| {
        case.app.with_state(|state| {
            state.account().workspace_id.as_deref() == Some("another-workspace")
        })
    });
    release.notify_one();
    case.settle();
    assert!(!says(&case, "Old private answer"));
    assert!(!says(&case, "Old private question"));
    assert!(case.app.shell().unwrap().skip.entry.text().is_empty());
    no_skip_messages(&case);
}
fn local_voice_is_unavailable_without_hosted_fallback(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    let call = shell.skip.call.clone();
    let dictate = shell.skip.dictate.clone();
    assert!(!call.is_sensitive());
    assert!(!dictate.is_sensitive());
    assert_eq!(call.tooltip_text().as_deref(), Some("On-device speech recognition and synthesis are not implemented in this app on Linux or Windows. Local text assistance remains available."));
    assert_eq!(dictate.tooltip_text().as_deref(), Some("On-device speech recognition is not implemented in this app on Linux or Windows. Recognized words cannot enter the draft here."));
    call.emit_clicked();
    dictate.emit_clicked();
    assert!(
        case.called("skip_panel.voice_state").is_empty(),
        "An unavailable native driver needs no unused capability fixture"
    );
    assert!(case.called("skip_panel.voice_start").is_empty());
    assert!(case.called("skip_panel.voice_usage").is_empty());
    assert!(shell.skip.entry.text().is_empty());
    no_skip_messages(&case);
}

fn local_stream_cancels_and_restores_on_core_disconnect(runtime: &tokio::runtime::Runtime) {
    let release = Arc::new(Notify::new());
    let case = Case::with(runtime, |core| {
        local(core);
        core.answer("skip_panel.ask_stream", json!({"id":"local-question"}));
        core.answer("skip_panel.ask_cancel", json!({}));
        let release = release.clone();
        core.answer("skip_panel.ask_read", Answer::with(move |_| {
            let release = release.clone();
            async move { release.notified().await; Ok(json!({"seq":1,"text":"Late answer","tool":null,"answer":{"message":"Late answer","suggestions":[],"actions":[]}})) }
        }));
    });
    open(&case);
    let entry = case.app.shell().unwrap().skip.entry.clone();
    send(&case, "Why?");
    case.pump(|case| !case.called("skip_panel.ask_read").is_empty());
    case.app.on_connection(false, None);
    assert_eq!(entry.text(), "Why?");
    assert!(!case.app.skip_enabled());
    let owner = case.core.connections_for("skip_panel.ask_stream")[0];
    release.notify_one();
    case.pump(|case| case.core.connection_closed(owner));
    case.settle();
    assert!(!says(&case, "Late answer"));
    assert!(
        case.called("skip_panel.ask").is_empty(),
        "stream interruption never falls back to another request"
    );
    no_skip_messages(&case);
}

fn multiline_composer_keeps_newlines_and_submits_only_on_modifier_return(
    runtime: &tokio::runtime::Runtime,
) {
    let release = Arc::new(Notify::new());
    let first = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let case = Case::with(runtime, |core| {
        local(core);
        let (release, first) = (release.clone(), first.clone());
        core.answer(
            "skip_panel.ask",
            Answer::with(move |_| {
                let (release, first) = (release.clone(), first.clone());
                async move {
                    if first.swap(false, Ordering::SeqCst) {
                        release.notified().await;
                    }
                    Ok(json!({"message":"Done","suggestions":[],"actions":[]}))
                }
            }),
        );
    });
    open(&case);
    let shell = case.app.shell().unwrap();
    assert!(!shell.skip.content.is_visible());
    assert!(!shell.skip.context_chips.is_visible());
    let input = shell.skip.entry.clone();
    let controllers = input.view.observe_controllers();
    let keys = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|controller| controller.downcast::<gtk::EventControllerKey>().ok())
        .find(|controller| controller.name().as_deref() == Some("skip-input-submit"))
        .unwrap();
    input.set_text("First line");
    assert!(!keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Return,
            &0u32,
            &gtk::gdk::ModifierType::empty()
        ]
    ));
    input
        .view
        .emit_by_name::<()>("insert-at-cursor", &[&"\nSecond line"]);
    assert_eq!(input.text(), "First line\nSecond line");
    assert!(case.called("skip_panel.ask").is_empty());
    assert!(keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Return,
            &0u32,
            &gtk::gdk::ModifierType::META_MASK
        ]
    ));
    case.pump(|case| case.called("skip_panel.ask").len() == 1);
    assert_eq!(
        case.called("skip_panel.ask")[0]["question"],
        "First line\nSecond line"
    );
    input.set_text("Draft while busy");
    assert!(keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Return,
            &0u32,
            &gtk::gdk::ModifierType::CONTROL_MASK
        ]
    ));
    assert_eq!(case.called("skip_panel.ask").len(), 1);
    assert_eq!(input.text(), "Draft while busy");
    release.notify_one();
    case.pump(|case| !case.app.with_state(|state| state.skip.asking()));
    assert!(keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Return,
            &0u32,
            &gtk::gdk::ModifierType::CONTROL_MASK
        ]
    ));
    case.pump(|case| {
        case.called("skip_panel.ask").len() == 2
            && !case.app.with_state(|state| state.skip.asking())
    });
    assert_eq!(
        case.called("skip_panel.ask")[1]["question"],
        "Draft while busy"
    );
    no_skip_messages(&case);
}

fn multiline_context_picker_preserves_draft_and_does_not_submit(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    let popover = shell.skip.tray.clone();
    shell.skip.entry.set_text("A question\n@");
    case.pump(|_| popover.is_visible());
    buttons(&popover, "Session")[0].emit_clicked();
    let row = case.app.session_rows().remove(0);
    buttons(&popover, &row.title())[0].emit_clicked();
    assert_eq!(shell.skip.entry.text(), "A question\n");
    assert_eq!(shell.skip.scopes.borrow().len(), 1);
    assert!(shell.skip.scopes.borrow()[0]
        .reference
        .contains(&row.session_id()));
    assert!(shell.skip.context_chips.is_visible());
    assert!(case.called("skip_panel.ask").is_empty());
    no_skip_messages(&case);
}

fn table_ask_captures_only_the_filtered_visible_page(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let uploaded: Vec<_> = (0..12)
        .map(|index| {
            upload_row(
                "codex",
                &format!("scope-{index:02}"),
                &format!("Scoped {index:02}"),
                "/work",
                false,
                "not_shared",
            )
        })
        .collect();
    case.answer(
        "uploader.sessions.list",
        json!({"sharing_mode":"selected", "sessions":uploaded}),
    );
    case.app.refresh_uploader(true);
    case.pump(|case| case.app.with_state(|state| state.sessions.len() == 12));
    case.app.set_session_search("title:Scoped");
    case.app.go(Page::Sessions);
    case.settle();
    let visible = case.chats();
    assert_eq!(visible.len(), 10);
    let reads = case.called("uploader.sessions.list").len();
    let shell = case.app.shell().unwrap();
    // The Orchestrator button, between Filter and Display, opens the question.
    let mut toggles = Vec::new();
    walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
        if let Some(toggle) = widget.downcast_ref::<gtk::ToggleButton>() {
            if toggle.tooltip_text().as_deref() == Some("Ask the Orchestrator about these sessions") {
                toggles.push(toggle.clone());
            }
        }
    });
    assert_eq!(toggles.len(), 1);
    assert!(toggles[0].is_visible());
    toggles[0].emit_clicked();
    assert!(toggles[0].is_active());
    case.settle();
    let mut fields = Vec::new();
    walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
        if let Some(entry) = widget.downcast_ref::<gtk::Entry>() {
            if gtk::prelude::WidgetExt::is_visible(entry) && entry.placeholder_text().as_deref() == Some("Ask the Orchestrator about these sessions…") {
                fields.push(entry.clone());
            }
        }
    });
    assert_eq!(fields.len(), 1);
    fields[0].set_text("What needs me?");
    fields[0].emit_activate();
    // The answer opens in place, under the question; the page stays put.
    case.pump(|case| {
        labels(&case.app.shell().unwrap().agent_chats.root)
            .iter()
            .any(|line| line.contains("Two sessions need you."))
    });
    assert_eq!(case.app.page(), Page::Sessions);
    assert!(!says(&case, "Two sessions need you."), "Nothing joins the Orchestrator until Continue");
    // Continue shows once the answer is finished.
    let continue_buttons = |root: &gtk::Widget| {
        let mut more = Vec::new();
        walk(root, &mut |widget| {
            if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                if button.has_css_class("session-ask-card-more") && button.is_visible() {
                    more.push(button.clone());
                }
            }
        });
        more
    };
    case.pump(|_| continue_buttons(shell.agent_chats.root.upcast_ref()).len() == 1);
    let more = continue_buttons(shell.agent_chats.root.upcast_ref());
    assert_eq!(more.len(), 1);
    more[0].emit_clicked();
    assert_eq!(case.app.page(), Page::Home);
    case.pump(|case| says(case, "Two sessions need you."));
    case.pump(|case| says(case, "What needs me?"));
    let asked = &case.called("skip_panel.ask")[0];
    let context = asked["page"]["text"].as_str().unwrap();
    assert!(context.contains("title:Scoped"));
    for index in 0..12 {
        assert_eq!(
            context.contains(&format!("Scoped {index:02}")),
            visible.contains(&format!("codex:scope-{index:02}"))
        );
    }
    assert!(!context.contains("Only the reference is available"));
    assert!(!context.contains("API work"));
    assert_eq!(
        case.called("uploader.sessions.list").len(),
        reads,
        "Choosing current rows must not fetch more history"
    );
    no_skip_messages(&case);
}

fn old_context_choice_cannot_cross_a_workspace_switch(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    let popover = shell.skip.tray.clone();
    shell.skip.entry.set_text("@");
    case.pump(|_| popover.is_visible());
    buttons(&popover, "Session")[0].emit_clicked();
    let old_choice = buttons(&popover, &case.app.session_rows()[0].title())[0].clone();
    let mut next = workspace_snapshot();
    next["account"]["workspace_id"] = json!("next-context-workspace");
    case.set_state(next);
    case.pump(|case| {
        case.app.with_state(|state| {
            state.account().workspace_id.as_deref() == Some("next-context-workspace")
        }) && case.app.skip_enabled()
    });
    old_choice.emit_clicked();
    let current = case.app.shell().unwrap();
    assert!(
        current.skip.scopes.borrow().is_empty(),
        "Queued old selections must not add old-owner references"
    );
    assert!(current.skip.captured_context.borrow().is_empty());
    assert!(current.skip.entry.text().is_empty());
    assert!(case.called("skip_panel.ask").is_empty());
    no_skip_messages(&case);
}

fn failed_status_read_keeps_inflight_answer_until_explicit_unavailable(
    runtime: &tokio::runtime::Runtime,
) {
    let release = Arc::new(Notify::new());
    let case = Case::with(runtime, |core| {
        local(core);
        core.answer("skip_panel.ask_stream", json!({"id":"held-answer"}));
        let release = release.clone();
        core.answer("skip_panel.ask_read", Answer::with(move |_| {
            let release = release.clone();
            async move { release.notified().await; Ok(json!({"seq":1,"text":"Late private answer","tool":null,"answer":{"message":"Late private answer","suggestions":[],"actions":[]}})) }
        }));
    });
    open(&case);
    send(&case, "Keep this question");
    case.pump(|case| !case.called("skip_panel.ask_read").is_empty());
    let socket = case.core.connections_for("skip_panel.ask_stream")[0];
    let before = case.called("skip_panel.state").len();
    case.answer(
        "skip_panel.state",
        Answer::fail(ErrorKind::CloudFailed, "Transient status timeout"),
    );
    case.app.load_settings();
    case.pump(|case| case.called("skip_panel.state").len() > before);
    case.settle();
    assert!(case.app.skip_enabled());
    assert!(!case.core.connection_closed(socket));
    assert_eq!(case.app.page(), Page::Home);
    assert!(case.app.shell().unwrap().skip.entry.text().is_empty());
    case.answer(
        "skip_panel.state",
        json!({"enabled":true,"enabled_by_environment":false,"available":false}),
    );
    case.app.load_settings();
    case.pump(|case| !case.app.skip_enabled());
    assert_eq!(
        case.app.shell().unwrap().skip.entry.text(),
        "Keep this question"
    );
    assert_eq!(case.app.page(), Page::Sessions);
    release.notify_one();
    // The fake server observes EOF only after its held handler returns.
    case.pump(|case| case.core.connection_closed(socket));
    case.settle();
    assert!(!says(&case, "Late private answer"));
    assert_eq!(case.called("skip_panel.ask_stream").len(), 1);
    no_skip_messages(&case);
}

fn hidden_captured_session_is_dropped_before_send(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    let reference = "session:codex:one".to_string();
    shell.skip.scopes.borrow_mut().push(OrchestratorScope {
        kind: "Session".into(),
        title: "Private hidden title".into(),
        reference: reference.clone(),
    });
    shell
        .skip
        .captured_context
        .borrow_mut()
        .insert(reference.clone(), "Private captured transcript".into());
    shell
        .skip
        .captured_session_keys
        .borrow_mut()
        .insert(reference, vec!["codex:one".into()]);
    case.app.set_sessions_hidden(vec!["codex:one".into()], true);
    send(&case, "What now?");
    case.pump(|case| says(case, "Two sessions need you."));
    let payload = case.called("skip_panel.ask")[0].to_string();
    assert!(!payload.contains("Private captured transcript"));
    assert!(!payload.contains("Private hidden title"));
    assert!(!payload.contains("codex:one"));
    assert!(payload.contains("What now?"));
    no_skip_messages(&case);
}

fn hiding_an_unrelated_session_keeps_a_period(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, local);
    open(&case);
    let shell = case.app.shell().unwrap();
    let reference = "[Time: This week]".to_string();
    shell.skip.scopes.borrow_mut().push(OrchestratorScope {
        kind: "Time".into(),
        title: "This week".into(),
        reference: reference.clone(),
    });
    shell
        .skip
        .captured_context
        .borrow_mut()
        .insert(reference.clone(), "Stale period text".into());
    shell
        .skip
        .captured_session_keys
        .borrow_mut()
        .insert(reference, Vec::new());
    case.app.set_sessions_hidden(vec!["codex:noisy".into()], true);
    send(&case, "What now?");
    case.pump(|case| says(case, "Two sessions need you."));
    let payload = case.called("skip_panel.ask")[0].to_string();
    assert!(payload.contains("[Time: This week]"));
    assert!(!payload.contains("Stale period text"));
    no_skip_messages(&case);
}

/// With `PARITY_CAPTURE_DIR` set, saves the Orchestrator, a Sessions
/// question answered in place, the Orchestrator after Continue, and
/// Settings, as `capture_parity` does.
fn capture_orchestrator_parity(runtime: &tokio::runtime::Runtime) {
    if std::env::var("PARITY_CAPTURE_DIR").is_err() {
        return;
    }
    let case = Case::with(runtime, local);
    open(&case);
    capture_parity(&case, "gtk-orchestrator");
    case.app.go(Page::Sessions);
    case.settle();
    let shell = case.app.shell().unwrap();
    let mut toggles = Vec::new();
    walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
        if let Some(toggle) = widget.downcast_ref::<gtk::ToggleButton>() {
            if toggle.tooltip_text().as_deref() == Some("Ask the Orchestrator about these sessions") {
                toggles.push(toggle.clone());
            }
        }
    });
    toggles[0].emit_clicked();
    case.settle();
    let mut fields = Vec::new();
    walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
        if let Some(entry) = widget.downcast_ref::<gtk::Entry>() {
            if entry.placeholder_text().as_deref() == Some("Ask the Orchestrator about these sessions…") {
                fields.push(entry.clone());
            }
        }
    });
    fields[0].set_text("What needs me?");
    fields[0].emit_activate();
    let more = |root: &gtk::Widget| {
        let mut found = Vec::new();
        walk(root, &mut |widget| {
            if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                if button.has_css_class("session-ask-card-more") && button.is_visible() {
                    found.push(button.clone());
                }
            }
        });
        found
    };
    case.pump(|_| more(shell.agent_chats.root.upcast_ref()).len() == 1);
    capture_parity(&case, "gtk-sessions-ask");
    more(shell.agent_chats.root.upcast_ref())[0].emit_clicked();
    case.pump(|case| says(case, "Two sessions need you."));
    capture_parity(&case, "gtk-orchestrator-continued");
    case.app.go(Page::Settings(Pane::General));
    case.pump(|case| case.app.with_state(|state| state.settings.is_some()));
    capture_parity(&case, "gtk-settings");
    for (pane, name) in [
        (Pane::Starting, "gtk-settings-starting"),
        (Pane::Sharing, "gtk-settings-sharing"),
        (Pane::Account, "gtk-settings-account"),
        (Pane::Diagnostics, "gtk-settings-diagnostics"),
    ] {
        case.app.go(Page::Settings(pane));
        case.settle();
        capture_parity(&case, name);
    }
}

pub const TESTS: &[(&str, Test)] = &[
    ("capture_orchestrator_parity", capture_orchestrator_parity),
    (
        "failed_status_read_keeps_inflight_answer_until_explicit_unavailable",
        failed_status_read_keeps_inflight_answer_until_explicit_unavailable,
    ),
    (
        "hidden_captured_session_is_dropped_before_send",
        hidden_captured_session_is_dropped_before_send,
    ),
    (
        "hiding_an_unrelated_session_keeps_a_period",
        hiding_an_unrelated_session_keeps_a_period,
    ),
    (
        "table_ask_captures_only_the_filtered_visible_page",
        table_ask_captures_only_the_filtered_visible_page,
    ),
    (
        "old_context_choice_cannot_cross_a_workspace_switch",
        old_context_choice_cannot_cross_a_workspace_switch,
    ),
    (
        "multiline_composer_keeps_newlines_and_submits_only_on_modifier_return",
        multiline_composer_keeps_newlines_and_submits_only_on_modifier_return,
    ),
    (
        "multiline_context_picker_preserves_draft_and_does_not_submit",
        multiline_context_picker_preserves_draft_and_does_not_submit,
    ),
    (
        "local_stream_cancels_and_restores_on_core_disconnect",
        local_stream_cancels_and_restores_on_core_disconnect,
    ),
    (
        "legacy_or_unavailable_provider_hides_every_assistant_entry",
        legacy_or_unavailable_provider_hides_every_assistant_entry,
    ),
    (
        "skip_home_shortcuts_keep_thread_and_draft",
        skip_home_shortcuts_keep_thread_and_draft,
    ),
    ("open_agent_from_skip", open_agent_from_skip),
    (
        "local_question_uses_provider_rpc_and_keeps_context",
        local_question_uses_provider_rpc_and_keeps_context,
    ),
    (
        "failed_local_question_restores_draft_without_retry",
        failed_local_question_restores_draft_without_retry,
    ),
    (
        "local_answer_from_previous_workspace_is_discarded",
        local_answer_from_previous_workspace_is_discarded,
    ),
    (
        "local_voice_is_unavailable_without_hosted_fallback",
        local_voice_is_unavailable_without_hosted_fallback,
    ),
];
