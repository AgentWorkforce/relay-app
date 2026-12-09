use super::pages::named;
use super::*;

fn expired_facet_cursor_restarts_without_another_session_query(runtime: &tokio::runtime::Runtime) {
    let (release_facets, held_facets) = tokio::sync::watch::channel(false);
    let rounds = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = rounds.clone();
    let case = Case::with(runtime, move |core| {
        core.answer("uploader.sessions.query", Answer::Value(json!({"archived_keys":["codex:old-archive"],"sessions":[upload_row("codex","old-archive","Old archive","/work",false,"not_shared")],"local_sessions":[],"revision":1,"unchanged":false,"verification_pending":false,"candidates_scanned":0,"next_cursor":null})));
        core.answer("uploader.sessions.facets", Answer::with(move |params| {
            let seen = seen.clone();
            let mut held = held_facets.clone();
            async move {
                held.wait_for(|released| *released).await.unwrap();
                if params["cursor"] == "expired" { return Err(RpcError::new(ErrorKind::Busy, "Facet membership changed")); }
                let round = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(if round == 0 { json!({"harnesses":["codex"],"projects":[],"revision":1,"next_cursor":"expired"}) }
                else { json!({"harnesses":["codex","claude"],"projects":["complete"],"revision":2,"next_cursor":null}) })
            }
        }));
    });
    case.set_state(workspace_snapshot());
    // The window opens on Home; these read Sessions.
    case.app.go(Page::Sessions);
    case.app.show_window();
    case.pump(|case| case.app.shell().is_some());
    // Initial Relay/roster replies can legitimately restart the session query.
    // Hold the facet read until those query inputs and the rendered page settle.
    case.pump(|case| {
        case.app.window().is_mapped()
            && case.app.with_state(|s| {
                !s.local_sessions.is_empty()
                    && !s.roster.is_empty()
                    && !s.refreshing_sessions
                    && !s.stale_sessions
                    && s.session_query.facets_loading
            })
            && case.called("uploader.sessions.facets").len() == 1
            && case.chats().contains(&"codex:old-archive".into())
    });
    let queries_before_repair = case.called("uploader.sessions.query").len();
    release_facets.send(true).unwrap();
    case.pump(|case| {
        case.app.with_state(|s| {
            !s.session_query.facets_loading
                && s.session_query
                    .facets
                    .as_ref()
                    .is_some_and(|f| f.revision == 2)
        })
    });
    assert_eq!(
        case.app
            .with_state(|s| s.session_query.facets.as_ref().unwrap().projects.clone()),
        ["complete"]
    );
    assert!(
        case.app.with_state(|s| s
            .session_query
            .archived_keys
            .as_ref()
            .is_some_and(|keys| keys.contains("codex:old-archive"))),
        "Page archive classification must survive the bounded recent-agent list"
    );
    assert_eq!(rounds.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(
        case.called("uploader.sessions.facets")
            .iter()
            .map(|params| params["cursor"].clone())
            .collect::<Vec<_>>(),
        [Value::Null, json!("expired"), Value::Null]
    );
    assert_eq!(
        case.called("uploader.sessions.query").len(),
        queries_before_repair,
        "Repairing an expired facet cursor must not restart the session query"
    );
}

fn an_earlier_query_response_cannot_replace_the_new_search(runtime: &tokio::runtime::Runtime) {
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let case = Case::with(runtime, move |core| {
        core.answer("uploader.sessions.query", Answer::with(move |params| {
            let gate = gate.clone();
            async move {
                let query = params["query"].as_str().unwrap_or("");
                if query == "old" { gate.notified().await; }
                let id = if query.is_empty() { "initial" } else { query };
                Ok(json!({"sessions":[upload_row("codex",id,id,"/work/relay",false,"not_shared")],"local_sessions":[],"revision":1,"unchanged":false,"candidates_scanned":1,"next_cursor":null}))
            }
        }));
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| case.app.with_state(|s| !s.sessions.is_empty()));
    case.app.set_session_search("old");
    case.pump(|case| {
        case.called("uploader.sessions.query")
            .iter()
            .any(|p| p["query"] == "old")
    });
    let mut config = case.app.session_view_configuration();
    config.search = "new".into();
    config.sort.column = agent_relay_app::models::LocalSessionSortColumn::Reasoning;
    case.app
        .apply_session_view(&agent_relay_app::models::SavedSessionView {
            id: 1,
            name: "saved".into(),
            configuration: config,
        })
        .unwrap();
    assert_ne!(
        case.app.session_view_configuration().sort.column,
        agent_relay_app::models::LocalSessionSortColumn::Reasoning
    );
    release.notify_one();
    case.pump(|case| {
        case.app.with_state(|s| {
            assert!(s.sessions.iter().all(|row| row.session_id != "old"));
            !s.refreshing_sessions
                && s.sessions
                    .first()
                    .is_some_and(|row| row.session_id == "new")
        })
    });
    assert!(case
        .called("uploader.sessions.query")
        .iter()
        .any(|p| p["query"] == "new" && p["sort"] == "updated"));
}

/// A paged core: 200 newer chats, 200 older ones and 3 oldest, each page
/// ending on the cursor of the next.
fn three_query_pages(core: &FakeCore) {
    core.answer(
        "uploader.sessions.query",
        Answer::with(|params| async move { Ok(query_page(&params)) }),
    );
}

/// The page of [`three_query_pages`] that `params` asks for.
fn query_page(params: &Value) -> Value {
    let (name, count, next) = match params["cursor"].as_str() {
        None => ("newer", 200, json!("older")),
        Some("older") => ("older", 200, json!("oldest")),
        Some(_) => ("oldest", 3, Value::Null),
    };
    let rows: Vec<Value> = (0..count)
        .map(|i| {
            upload_row(
                "codex",
                &format!("{name}-{i}"),
                &format!("Chat {name} {i}"),
                "/work/relay",
                false,
                "not_shared",
            )
        })
        .collect();
    json!({"sessions":rows,"local_sessions":[],"revision":1,"unchanged":false,"verification_pending":false,"candidates_scanned":count,"next_cursor":next})
}

/// The controls page already cached rows. Core query pages are fetched only
/// by an explicit Next at the end of the cached presentation pages.
fn page_button(case: &Case, tooltip: &str) -> gtk::Button {
    let mut found = Vec::new();
    walk(
        case.app.shell().unwrap().agent_chats.root.upcast_ref(),
        &mut |widget| {
            if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                if button.tooltip_text().as_deref() == Some(tooltip) {
                    found.push(button.clone());
                }
            }
        },
    );
    found
        .pop()
        .unwrap_or_else(|| panic!("No {tooltip} pager control"))
}

/// Match a person's click: a programmatic signal otherwise also fires on a
/// disabled button while a background refresh temporarily forbids older reads.
fn next_page_when_ready(case: &Case) {
    case.pump(|case| {
        page_button(case, "Next page").is_sensitive()
            && case.app.with_state(|state| !state.refreshing_sessions)
    });
    page_button(case, "Next page").emit_clicked();
}

fn rows_per_page(case: &Case, rows: usize) {
    let mut choices = Vec::new();
    walk(
        case.app.shell().unwrap().agent_chats.root.upcast_ref(),
        &mut |widget| {
            if let Some(choice) = widget.downcast_ref::<gtk::DropDown>() {
                if choice
                    .model()
                    .and_downcast::<gtk::StringList>()
                    .is_some_and(|model| model.string(0).as_deref() == Some("10"))
                {
                    choices.push(choice.clone());
                }
            }
        },
    );
    let index = [10, 25, 50, 100]
        .iter()
        .position(|size| *size == rows)
        .expect("Supported presentation size");
    choices
        .pop()
        .expect("Rows per page")
        .set_selected(index as u32);
}

fn show_hidden_control(case: &Case) -> gtk::Switch {
    let mut display = None;
    walk(
        case.app
            .shell()
            .unwrap()
            .agent_chats
            .search_controls
            .upcast_ref(),
        &mut |widget| {
            if let Some(button) = widget.downcast_ref::<gtk::MenuButton>() {
                if button.label().as_deref() == Some("Display") {
                    display = Some(button.clone());
                }
            }
        },
    );
    let display = display.expect("Display");
    display.popup();
    let mut switches = Vec::new();
    let mut labelled = false;
    walk(display.popover().unwrap().upcast_ref(), &mut |widget| {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            labelled |= label.text() == "Show hidden sessions";
        }
        if let Some(switch) = widget.downcast_ref::<gtk::Switch>() {
            switches.push(switch.clone());
        }
    });
    assert!(labelled, "Display labels its hidden-session switch");
    assert_eq!(switches.len(), 1, "Display has one hidden-session switch");
    switches.pop().expect("Show hidden sessions")
}

fn paged_case(runtime: &tokio::runtime::Runtime) -> Case {
    let case = Case::with(runtime, three_query_pages);
    case.set_state(workspace_snapshot());
    case.app.go(Page::Sessions);
    case.app.show_window();
    case.pump(|case| {
        case.app
            .shell()
            .is_some_and(|shell| shell.agent_chats.row_keys().len() == 10)
            && case.app.with_state(|state| {
                state.sessions.len() == 200 && !state.refreshing_sessions && !state.stale_sessions
            })
    });
    case.settle();
    case
}

fn presentation_sizes_and_cached_navigation_never_fetch_older_pages(
    runtime: &tokio::runtime::Runtime,
) {
    let case = paged_case(runtime);
    let queries = case.called("uploader.sessions.query").len();
    for size in [25, 50, 100, 10] {
        rows_per_page(&case, size);
        assert_eq!(case.chats().len(), size);
        assert!(!page_button(&case, "Previous page").is_sensitive());
        assert!(page_button(&case, "Next page").is_sensitive());
    }
    rows_per_page(&case, 100);
    let first = case.chats();
    page_button(&case, "Next page").emit_clicked();
    let second = case.chats();
    assert_eq!(second.len(), 100);
    assert!(second.iter().all(|key| !first.contains(key)));
    let adjustment = case.app.shell().unwrap().agent_chats.scroller.vadjustment();
    case.pump(|_| adjustment.page_size() > 0.0 && adjustment.upper() > adjustment.page_size());
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    for _ in 0..3 {
        adjustment.emit_by_name::<()>("value-changed", &[]);
    }
    case.settle();
    assert_eq!(
        case.chats(),
        second,
        "Scroll does not change the presentation page"
    );
    assert_eq!(case.called("uploader.sessions.query").len(), queries);
    assert_eq!(
        case.app.with_state(|state| state.session_query.older_pages),
        0
    );
    page_button(&case, "Previous page").emit_clicked();
    assert_eq!(case.chats(), first);
    rows_per_page(&case, 25);
    assert_eq!(case.chats().len(), 25);
    assert!(!page_button(&case, "Previous page").is_sensitive());
}

fn replacing_the_sessions_surface_resets_the_pager_without_fetching_history(
    runtime: &tokio::runtime::Runtime,
) {
    let case = paged_case(runtime);
    rows_per_page(&case, 100);
    let first = case.chats();
    page_button(&case, "Next page").emit_clicked();
    assert_ne!(case.chats(), first);
    let shell = case.app.shell().unwrap();
    let old_root = shell.agent_chats.root.downgrade();
    let old_adjustment = shell.agent_chats.scroller.vadjustment();
    drop(shell);
    case.app.update_state(|state| state.signing_out = true);
    case.app.render();
    case.app.update_state(|state| state.signing_out = false);
    case.app.render();
    case.pump(|case| {
        case.app
            .shell()
            .is_some_and(|shell| shell.agent_chats.row_keys().len() == 100)
            && case.app.with_state(|state| !state.refreshing_sessions)
    });
    assert_eq!(
        case.chats(),
        first,
        "The new surface starts at its first presentation page"
    );
    assert!(!page_button(&case, "Previous page").is_sensitive());
    assert!(old_root.upgrade().is_none_or(|old| !old.is_mapped()));
    old_adjustment.set_value(old_adjustment.upper() - old_adjustment.page_size());
    old_adjustment.emit_by_name::<()>("value-changed", &[]);
    case.settle();
    assert_eq!(
        case.chats(),
        first,
        "An old surface cannot advance the replacement"
    );
    assert!(case
        .called("uploader.sessions.query")
        .iter()
        .all(|params| params["cursor"].is_null()));
}

fn next_fetches_bounded_core_pages_and_unhide_preserves_cached_history(
    runtime: &tokio::runtime::Runtime,
) {
    let hidden = "codex:older-5";
    let case = Case::seeded(
        runtime,
        three_query_pages,
        Arc::new(FakeService::default()),
        |prefs| prefs.set("hiddenSessions.v1", json!([hidden])).unwrap(),
    );
    case.set_state(workspace_snapshot());
    case.app.go(Page::Sessions);
    case.app.show_window();
    case.pump(|case| {
        case.app
            .shell()
            .is_some_and(|shell| shell.agent_chats.row_keys().len() == 10)
            && case.app.with_state(|state| {
                state.sessions.len() == 200 && !state.refreshing_sessions && !state.stale_sessions
            })
    });
    rows_per_page(&case, 100);
    next_page_when_ready(&case);
    assert_eq!(
        case.app.with_state(|state| state.session_query.older_pages),
        0
    );
    next_page_when_ready(&case);
    case.pump(|case| {
        case.app
            .with_state(|state| state.session_query.older_pages == 1 && !state.refreshing_sessions)
    });
    assert_eq!(case.chats().len(), 100);
    next_page_when_ready(&case);
    assert_eq!(case.chats().len(), 99);
    next_page_when_ready(&case);
    case.pump(|case| {
        case.app
            .with_state(|state| state.session_query.older_pages == 2 && !state.refreshing_sessions)
    });
    assert_eq!(case.app.session_rows().len(), 402);
    assert_eq!(case.chats().len(), 2);
    assert!(!page_button(&case, "Next page").is_sensitive());
    let cursors: Vec<_> = case
        .called("uploader.sessions.query")
        .iter()
        .map(|params| params["cursor"].clone())
        .filter(|cursor| !cursor.is_null())
        .collect();
    assert_eq!(cursors, [json!("older"), json!("oldest")]);
    assert!(case
        .called("uploader.sessions.query")
        .iter()
        .all(|params| params["hidden"] == json!([hidden]) && params["limit"] == 200));
    page_button(&case, "Previous page").emit_clicked();
    assert_eq!(case.chats().len(), 100);
    case.app.refresh_uploader(true);
    case.pump(|case| {
        case.app
            .with_state(|state| !state.refreshing_sessions && !state.stale_sessions)
    });
    assert_eq!(case.app.session_rows().len(), 402);
    assert_eq!(
        case.app.with_state(|state| state.session_query.older_pages),
        2
    );
    let show = show_hidden_control(&case);
    assert!(!show.is_active());
    show.set_active(true);
    case.pump(|case| {
        case.app.with_state(|state| {
            state.session_query.older_pages == 0
                && !state.refreshing_sessions
                && !state.stale_sessions
        })
    });
    assert!(case.app.show_hidden_sessions());
    assert!(!page_button(&case, "Previous page").is_sensitive());
    next_page_when_ready(&case);
    next_page_when_ready(&case);
    case.pump(|case| {
        case.app
            .with_state(|state| state.session_query.older_pages == 1 && !state.refreshing_sessions)
    });
    let root = case.app.shell().unwrap().agent_chats.root.clone();
    if !case.chats().contains(&hidden.into()) {
        next_page_when_ready(&case);
    }
    assert!(case.chats().contains(&hidden.into()));
    assert!(labels(&root).contains(&"Hidden".into()));
    let unhide = buttons(&root, "Unhide");
    assert_eq!(unhide.len(), 1);
    unhide[0].emit_clicked();
    case.pump(|case| {
        case.app.hidden_sessions().is_empty()
            && case
                .app
                .with_state(|state| !state.refreshing_sessions && !state.stale_sessions)
    });
    assert_eq!(saved_hidden(&case), Some(json!([])));
    assert_eq!(
        case.app.with_state(|state| state.session_query.older_pages),
        1,
        "Unhide preserves pages already read while hidden sessions show"
    );
    assert!(buttons(&root, "Unhide").is_empty());
    assert!(case
        .called("uploader.sessions.query")
        .iter()
        .any(|params| params["hidden"] == json!([]) && params["cursor"].is_null()));
}

fn hiding_an_offpage_key_stops_upload_once(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        core.answer("uploader.sessions.query",Answer::Value(json!({"sessions":[],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":0,"next_cursor":null})));
        core.answer(
            "uploader.sessions.exclude",
            Answer::Value(json!({"updated":1})),
        );
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|s| !s.refreshing_sessions && s.sessions_refreshed.is_some())
    });
    case.app
        .set_sessions_hidden(vec!["codex:off-page".into()], true);
    case.pump(|case| {
        case.called("uploader.sessions.exclude").len() == 1
            && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert!(case.app.hidden_sessions().contains("codex:off-page"));
    let before = case.called("uploader.sessions.query").len();
    case.app.refresh_uploader(true);
    case.pump(|case| {
        case.called("uploader.sessions.query").len() > before
            && case.app.with_state(|s| !s.refreshing_sessions)
    });
    assert_eq!(
        case.called("uploader.sessions.exclude").len(),
        1,
        "Confirmed offpage exclusions must not repeat on each poll"
    );
}

fn hidden_offpage_policy_change_stops_external_upload_without_idle_queries(
    runtime: &tokio::runtime::Runtime,
) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let included = Arc::new(AtomicBool::new(true));
    let policy = Arc::new(AtomicU64::new(10));
    let sharing = included.clone();
    let revision = policy.clone();
    let case = Case::with(runtime, move |core| {
        core.answer("uploader.sessions.query", Answer::Value(json!({"sessions":[],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":0,"next_cursor":null})));
        let status_revision = revision.clone();
        core.answer(
            "uploader.status",
            Answer::with(move |_| {
                let mut status = uploader();
                status["upload_policy_revision"] = json!(status_revision.load(Ordering::SeqCst));
                async move { Ok(status) }
            }),
        );
        core.answer(
            "uploader.sessions.exclude",
            Answer::with(move |_| {
                if sharing.swap(false, Ordering::SeqCst) {
                    revision.fetch_add(1, Ordering::SeqCst);
                }
                async { Ok(json!({"updated":1})) }
            }),
        );
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|s| s.status.is_some() && !s.refreshing_sessions)
    });
    case.settle();
    case.app
        .set_sessions_hidden(vec!["codex:off-page".into()], true);
    case.pump(|case| {
        !included.load(Ordering::SeqCst) && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    case.settle();
    case.app.refresh_uploader(false);
    case.settle();
    let exclusions = case.called("uploader.sessions.exclude").len();
    let queries = case.called("uploader.sessions.query").len();
    included.store(true, Ordering::SeqCst);
    policy.fetch_add(1, Ordering::SeqCst); // Counts, mode and filtered rows stay identical.
    case.app.refresh_uploader(false);
    case.pump(|case| {
        !included.load(Ordering::SeqCst) && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert!(case.app.hidden_sessions().contains("codex:off-page"));
    assert!(case.app.with_state(|s| s.sessions.is_empty()));
    case.app.refresh_uploader(false);
    case.settle();
    let settled_exclusions = case.called("uploader.sessions.exclude").len();
    for _ in 0..3 {
        case.app.refresh_uploader(false);
        case.settle();
    }
    assert_eq!(
        case.called("uploader.sessions.exclude").len(),
        settled_exclusions,
        "Unchanged policy must not repeat exclusions"
    );
    assert!(
        settled_exclusions - exclusions <= 2,
        "Policy change and acknowledgment must converge"
    );
    assert_eq!(
        case.called("uploader.sessions.query").len(),
        queries,
        "Policy-only reads must not restart history queries"
    );
}

fn hidden_policy_change_during_held_exclusion_cannot_confirm_old_write(
    runtime: &tokio::runtime::Runtime,
) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let included = Arc::new(AtomicBool::new(true));
    let policy = Arc::new(AtomicU64::new(10));
    let held = Arc::new(Notify::new());
    let requests = Arc::new(AtomicU64::new(0));
    let sharing = included.clone();
    let revision = policy.clone();
    let release = held.clone();
    let calls = requests.clone();
    let case = Case::with(runtime, move |core| {
        core.answer("uploader.sessions.query", Answer::Value(json!({"sessions":[],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":0,"next_cursor":null})));
        let status_revision = revision.clone();
        core.answer(
            "uploader.status",
            Answer::with(move |_| {
                let mut status = uploader();
                status["upload_policy_revision"] = json!(status_revision.load(Ordering::SeqCst));
                async move { Ok(status) }
            }),
        );
        core.answer(
            "uploader.sessions.exclude",
            Answer::with(move |_| {
                let request = calls.fetch_add(1, Ordering::SeqCst);
                if sharing.swap(false, Ordering::SeqCst) {
                    revision.fetch_add(1, Ordering::SeqCst);
                }
                let held = release.clone();
                async move {
                    if request == 0 {
                        held.notified().await;
                    }
                    Ok(json!({"updated":1}))
                }
            }),
        );
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|s| s.status.is_some() && !s.refreshing_sessions)
    });
    case.settle();
    case.app
        .set_sessions_hidden(vec!["codex:off-page".into()], true);
    case.pump(|_| requests.load(Ordering::SeqCst) == 1 && !included.load(Ordering::SeqCst));
    included.store(true, Ordering::SeqCst);
    let observed = policy.fetch_add(1, Ordering::SeqCst) + 1;
    case.app.refresh_uploader(false);
    case.pump(|case| {
        case.app
            .with_state(|s| s.session_query.upload_policy_revision == Some(observed as i64))
    });
    held.notify_one();
    case.pump(|case| {
        requests.load(Ordering::SeqCst) == 2
            && !included.load(Ordering::SeqCst)
            && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert!(case.app.hidden_sessions().contains("codex:off-page"));
    assert!(case
        .app
        .with_state(|s| !s.upload_errors.contains_key("codex:off-page")));
}

fn hidden_intent_waits_for_attach_and_busy_history(runtime: &tokio::runtime::Runtime) {
    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saved = ready.clone();
    let case = Case::with(runtime, move |core| {
        core.answer("uploader.sessions.query",Answer::Value(json!({"sessions":[],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":0,"next_cursor":null})));
        core.answer(
            "uploader.sessions.exclude",
            Answer::with(move |_| {
                let ready = saved.clone();
                async move {
                    if ready.load(std::sync::atomic::Ordering::SeqCst) {
                        Ok(json!({"updated":1}))
                    } else {
                        Err(RpcError::new(
                            ErrorKind::Busy,
                            "Session history is preparing.",
                        ))
                    }
                }
            }),
        );
    });
    case.app
        .set_sessions_hidden(vec!["codex:future".into()], true);
    case.pump(|case| case.app.with_state(|s| s.hiding_sessions.is_empty()));
    assert!(case.app.hidden_sessions().contains("codex:future"));
    assert!(case.called("uploader.sessions.exclude").is_empty());
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        !case.called("uploader.sessions.exclude").is_empty()
            && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert!(case.app.hidden_sessions().contains("codex:future"));
    assert!(case
        .app
        .with_state(|s| !s.session_query.hidden_confirmed.contains("codex:future")));
    case.settle();
    let queries = case.called("uploader.sessions.query").len();
    ready.store(true, std::sync::atomic::Ordering::SeqCst);
    case.pump(|case| {
        case.app
            .with_state(|s| s.session_query.hidden_confirmed.contains("codex:future"))
    });
    assert!(case.app.hidden_sessions().contains("codex:future"));
    assert_eq!(
        case.called("uploader.sessions.query").len(),
        queries,
        "Deferred exclusion retries must not spin listing queries"
    );
}

fn hidden_pending_toggle_survives_disconnect_and_reconciles_after_reconnect(
    runtime: &tokio::runtime::Runtime,
) {
    let (release_status, held_status) = tokio::sync::watch::channel(false);
    let held = Arc::new(Notify::new());
    let release = held.clone();
    let case = Case::with(runtime, move |core| {
        core.answer("uploader.sessions.query",Answer::Value(json!({"sessions":[upload_row("codex","held","Held", "/work/relay",false,"not_shared")],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":1,"next_cursor":null})));
        core.answer(
            "uploader.status",
            Answer::with(move |_| {
                let mut held = held_status.clone();
                async move {
                    held.wait_for(|released| *released).await.unwrap();
                    Ok(uploader())
                }
            }),
        );
        core.answer(
            "uploader.sessions.include",
            Answer::with(move |_| {
                let gate = release.clone();
                async move {
                    gate.notified().await;
                    Ok(json!({"updated":1}))
                }
            }),
        );
        core.answer(
            "uploader.sessions.exclude",
            Answer::Value(json!({"updated":1})),
        );
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|s| s.sessions.iter().any(|r| r.session_id == "held"))
    });
    // Query rows arrive independently of upload policy. The row alone does not
    // establish that its Upload control can accept the mutation under test.
    assert!(case
        .app
        .with_state(|s| s.status.is_none() && s.sessions_read_only()));
    case.app.change_uploads(vec!["codex:held".into()], true);
    assert!(case.called("uploader.sessions.include").is_empty());
    assert!(case.app.with_state(|s| s.busy_uploads.is_empty()));
    release_status.send(true).unwrap();
    case.pump(|case| case.app.with_state(|s| !s.sessions_read_only()));
    case.app.change_uploads(vec!["codex:held".into()], true);
    case.pump(|case| case.called("uploader.sessions.include").len() == 1);
    assert!(case
        .app
        .with_state(|s| s.busy_uploads.contains("codex:held")));
    case.app
        .set_sessions_hidden(vec!["codex:held".into()], true);
    assert!(case
        .app
        .with_state(|s| s.hiding_sessions.contains("codex:held")));
    case.app.on_connection(false, None);
    assert!(
        case.app.with_state(|s| s.hiding_sessions.is_empty()),
        "Disconnect must clear aborted hide markers"
    );
    assert!(case.app.hidden_sessions().contains("codex:held"));
    held.notify_one();
    case.app.on_connection(true, None);
    case.app
        .on_status(reader::result::<method::StatusGet>(workspace_snapshot()).unwrap());
    case.app.refresh_uploader(true);
    case.pump(|case| {
        case.app.with_state(|s| {
            s.session_query.hidden_confirmed.contains("codex:held") && s.hiding_sessions.is_empty()
        })
    });
    assert!(case.app.hidden_sessions().contains("codex:held"));
    assert!(!case.called("uploader.sessions.exclude").is_empty());
    case.app
        .set_sessions_hidden(vec!["codex:held".into()], false);
    assert!(
        !case.app.hidden_sessions().contains("codex:held"),
        "Reconnect must not leave an unhide-blocking marker"
    );
}

fn unhiding_claude_web_session_removes_target_and_history_aliases(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::new(runtime);
    let target = "claude-cloud:session_019a7SvoqfvBg4Z6zbjanBat";
    let history = "claude:cse_019a7SvoqfvBg4Z6zbjanBat";
    case.app
        .set_sessions_hidden(vec![target.into(), history.into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
    });
    assert!(case.app.hidden_sessions().contains(target));
    assert!(case.app.hidden_sessions().contains(history));
    assert!(case
        .app
        .with_state(|state| state.session_query.hidden_confirmed.contains(target)));

    case.app.set_sessions_hidden(vec![history.into()], false);

    assert!(!case.app.hidden_sessions().contains(target));
    assert!(!case.app.hidden_sessions().contains(history));
    assert!(case
        .app
        .with_state(|state| state.session_query.hidden_confirmed.is_empty()));
}

fn saved_hidden(case: &Case) -> Option<Value> {
    Preferences::load(case.prefs_path.clone())
        .get("hiddenSessions.v1")
        .cloned()
}

/// The uploader's page with the one Cursor chat, cursor:x.
fn cursor_x_page(included: bool) -> Value {
    let status = if included { "shared" } else { "not_shared" };
    json!({"sessions":[upload_row("cursor","x","Chat","/work/relay",included,status)],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":1,"next_cursor":null})
}

/// Answers as `exclude` does and, as the core does, records in `excluded`
/// that cursor:x is no longer shared once an exclusion of it has succeeded.
fn recording_exclusion(exclude: Answer, excluded: Arc<std::sync::atomic::AtomicBool>) -> Answer {
    Answer::with(move |params: Value| {
        let cursor_x = params["session_keys"] == json!(["cursor:x"]);
        let reply: std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Value, RpcError>> + Send>,
        > = match &exclude {
            Answer::Value(value) => Box::pin(std::future::ready(Ok(value.clone()))),
            Answer::Fail(error) => Box::pin(std::future::ready(Err(error.clone()))),
            Answer::With(answer) => answer(params),
        };
        let excluded = excluded.clone();
        async move {
            let reply = reply.await;
            if cursor_x && reply.is_ok() {
                excluded.store(true, Ordering::SeqCst);
            }
            reply
        }
    })
}

/// cursor:x is shared until an exclusion of it succeeds; the uploader's
/// pages report it not shared after that.
fn old_cursor_hide(runtime: &tokio::runtime::Runtime, exclude: Answer, saved: Value) -> Case {
    let excluded = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let read = excluded.clone();
    Case::seeded(
        runtime,
        move |core| {
            core.answer(
                "uploader.sessions.query",
                Answer::with(move |_| {
                    let page = cursor_x_page(!read.load(Ordering::SeqCst));
                    async move { Ok(page) }
                }),
            );
            core.answer(
                "uploader.sessions.exclude",
                recording_exclusion(exclude, excluded),
            );
        },
        Arc::new(FakeService::default()),
        |prefs| prefs.set("hiddenSessions.v1", saved).unwrap(),
    )
}

fn cursor_x_exclusions(case: &Case) -> usize {
    case.called("uploader.sessions.exclude")
        .iter()
        .filter(|params| params["session_keys"] == json!(["cursor:x"]))
        .count()
}

fn cursor_x_included(case: &Case) -> Option<bool> {
    case.app.with_state(|s| {
        s.sessions
            .iter()
            .find(|row| row.source == "cursor" && row.session_id == "x")
            .map(|row| row.included)
    })
}

/// The exclusion of cursor:x fails with `error` the first time and succeeds
/// after that.
fn fails_once(error: RpcError) -> (Answer, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let answer = Answer::with(move |_| {
        let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
        let error = error.clone();
        async move {
            if first {
                Err(error)
            } else {
                Ok(json!({"updated":1}))
            }
        }
    });
    (answer, calls)
}

/// A failed attempt keeps the old hide as it was saved, hidden, without a
/// row error and unconfirmed, and nothing is sent again before the backoff.
fn assert_old_cursor_hide_kept(case: &Case) {
    assert_eq!(saved_hidden(case), Some(json!(["cursor-cli:x"])));
    assert!(case.app.session_hidden("cursor:x"));
    assert!(case.app.with_state(|s| {
        !s.upload_errors.contains_key("cursor:x")
            && !s.session_query.hidden_confirmed.contains("cursor:x")
            && s.session_query.hidden_retry_waiting.contains("cursor:x")
    }));
    let queries = case.called("uploader.sessions.query").len();
    let exclusions = cursor_x_exclusions(case);
    case.app.refresh_uploader(true);
    case.pump(|case| {
        case.called("uploader.sessions.query").len() > queries
            && case.app.with_state(|s| !s.refreshing_sessions)
    });
    assert_eq!(
        cursor_x_exclusions(case),
        exclusions,
        "A session read does not send the exclusion again before the backoff"
    );
    assert!(case.app.with_state(|s| s.hiding_sessions.is_empty()));
}

/// The backoff sends the exclusion again; once it succeeds the hide is
/// dropped and the chat shows with sharing off, without a row error. The
/// row may only arrive with the session read that follows the drop.
fn assert_old_cursor_hide_dropped_after_retry(case: &Case) {
    case.pump(|case| {
        saved_hidden(case) == Some(json!([]))
            && !case.app.session_hidden("cursor:x")
            && cursor_x_included(case) == Some(false)
            && case.app.with_state(|s| {
                s.hiding_sessions.is_empty() && !s.upload_errors.contains_key("cursor:x")
            })
    });
}

fn a_failed_exclusion_keeps_an_old_cursor_hide_and_tries_again_later(
    runtime: &tokio::runtime::Runtime,
) {
    let (exclude, calls) = fails_once(RpcError::new(ErrorKind::Internal, "Cannot stop uploads"));
    let case = old_cursor_hide(runtime, exclude, json!(["cursor-cli:x"]));
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        calls.load(Ordering::SeqCst) == 1
            && case.app.with_state(|s| {
                s.hiding_sessions.is_empty()
                    && s.session_query.hidden_retry_waiting.contains("cursor:x")
            })
    });
    assert_old_cursor_hide_kept(&case);
    assert_eq!(cursor_x_exclusions(&case), 1);
    assert_old_cursor_hide_dropped_after_retry(&case);
    assert_eq!(cursor_x_exclusions(&case), 2);
}

fn a_failed_relay_turn_off_keeps_an_old_cursor_hide_and_tries_again_later(
    runtime: &tokio::runtime::Runtime,
) {
    let registered = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let unregisters = Arc::new(AtomicUsize::new(0));
    let (listed, unregistered, seen) =
        (registered.clone(), registered.clone(), unregisters.clone());
    // The uploader answers only after the chat's relay registration is
    // known, so the hide takes the chat off the relay first.
    let (read, local_read) = tokio::sync::watch::channel(false);
    let (status_read, query_read) = (local_read.clone(), local_read);
    let excluded = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shared = excluded.clone();
    let case = Case::seeded(
        runtime,
        move |core| {
            core.answer(
                "uploader.sessions.query",
                Answer::with(move |_| {
                    let mut read = query_read.clone();
                    let shared = shared.clone();
                    async move {
                        read.wait_for(|read| *read).await.unwrap();
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        Ok(cursor_x_page(!shared.load(Ordering::SeqCst)))
                    }
                }),
            );
            core.answer(
                "uploader.status",
                Answer::with(move |_| {
                    let mut read = status_read.clone();
                    async move {
                        read.wait_for(|read| *read).await.unwrap();
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        Ok(uploader())
                    }
                }),
            );
            core.answer(
                "sessions.list",
                Answer::with(move |_| {
                    let registration = if listed.load(Ordering::SeqCst) {
                        json!({"name":"chat","address":"chat@desk","added_by_session":false,"push":null})
                    } else {
                        Value::Null
                    };
                    read.send_replace(true);
                    async move {
                        Ok(json!({"sessions":[local_session("cursor-cli","x","Chat",true,registration)]}))
                    }
                }),
            );
            core.answer(
                "agents.unregister",
                Answer::with(move |_| {
                    let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
                    if !first {
                        unregistered.store(false, Ordering::SeqCst);
                    }
                    async move {
                        if first {
                            Err(RpcError::new(ErrorKind::Internal, "Relay is unavailable"))
                        } else {
                            Ok(json!({"removed":true}))
                        }
                    }
                }),
            );
            core.answer(
                "uploader.sessions.exclude",
                recording_exclusion(json!({"updated":1}).into(), excluded),
            );
        },
        Arc::new(FakeService::default()),
        |prefs| {
            prefs
                .set("hiddenSessions.v1", json!(["cursor-cli:x"]))
                .unwrap()
        },
    );
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        unregisters.load(Ordering::SeqCst) == 1
            && case.app.with_state(|s| {
                s.hiding_sessions.is_empty()
                    && s.session_query.hidden_retry_waiting.contains("cursor:x")
            })
    });
    assert_eq!(cursor_x_exclusions(&case), 0);
    assert_old_cursor_hide_kept(&case);
    assert_eq!(unregisters.load(Ordering::SeqCst), 1);
    assert_old_cursor_hide_dropped_after_retry(&case);
    assert_eq!(unregisters.load(Ordering::SeqCst), 2);
    assert_eq!(cursor_x_exclusions(&case), 1);
    assert!(!registered.load(Ordering::SeqCst));
}

/// A core whose reads the case orders: cursor:x is hidden as `saved`, and
/// `sessions.list` and the exclusion answer only once released.
struct HeldHide {
    case: Case,
    list: tokio::sync::watch::Sender<bool>,
    exclude: tokio::sync::watch::Sender<bool>,
    registered: Arc<std::sync::atomic::AtomicBool>,
    unregisters: Arc<AtomicUsize>,
}

impl HeldHide {
    fn new(runtime: &tokio::runtime::Runtime, saved: Value, on_relay: bool) -> HeldHide {
        let registered = Arc::new(std::sync::atomic::AtomicBool::new(on_relay));
        let excluded = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let unregisters = Arc::new(AtomicUsize::new(0));
        let (list, list_held) = tokio::sync::watch::channel(false);
        let (exclude, exclude_held) = tokio::sync::watch::channel(false);
        let (listed, off, seen, read) = (
            registered.clone(),
            registered.clone(),
            unregisters.clone(),
            excluded.clone(),
        );
        let case = Case::seeded(
            runtime,
            move |core| {
                core.answer(
                    "uploader.sessions.query",
                    Answer::with(move |_| {
                        let page = cursor_x_page(!read.load(Ordering::SeqCst));
                        async move { Ok(page) }
                    }),
                );
                core.answer(
                    "sessions.list",
                    Answer::with(move |_| {
                        let mut held = list_held.clone();
                        let listed = listed.clone();
                        async move {
                            held.wait_for(|released| *released).await.unwrap();
                            let registration = if listed.load(Ordering::SeqCst) {
                                json!({"name":"chat","address":"chat@desk","added_by_session":false,"push":null})
                            } else {
                                Value::Null
                            };
                            Ok(json!({"sessions":[local_session("cursor-cli","x","Chat",true,registration)]}))
                        }
                    }),
                );
                core.answer(
                    "agents.unregister",
                    Answer::with(move |_| {
                        seen.fetch_add(1, Ordering::SeqCst);
                        off.store(false, Ordering::SeqCst);
                        async { Ok(json!({"removed":true})) }
                    }),
                );
                let held = Answer::with(move |_| {
                    let mut held = exclude_held.clone();
                    async move {
                        held.wait_for(|released| *released).await.unwrap();
                        Ok(json!({"updated":1}))
                    }
                });
                core.answer(
                    "uploader.sessions.exclude",
                    recording_exclusion(held, excluded),
                );
            },
            Arc::new(FakeService::default()),
            |prefs| prefs.set("hiddenSessions.v1", saved).unwrap(),
        );
        case.set_state(workspace_snapshot());
        // The uploader answers first, so the hide starts without the list.
        case.pump(|case| cursor_x_exclusions(case) == 1);
        assert!(case.app.with_state(|s| {
            s.local_sessions.is_empty() && s.hiding_sessions.contains("cursor:x")
        }));
        HeldHide {
            case,
            list,
            exclude,
            registered,
            unregisters,
        }
    }

    /// The list answers, with the chat on the relay, while the exclusion is
    /// still in flight; the session reads that starts end before it answers.
    fn list_during_exclusion(&self) {
        self.list.send(true).unwrap();
        self.case
            .pump(|case| case.app.with_state(|s| listed_on_relay(&s.local_sessions)));
        self.case.settle();
        self.case.pump(|case| {
            case.app.with_state(|s| {
                !s.refreshing_sessions && !s.refreshing_uploader && !s.stale_sessions
            })
        });
        assert!(self
            .case
            .app
            .with_state(|s| s.hiding_sessions.contains("cursor:x")));
        assert_eq!(self.unregisters.load(Ordering::SeqCst), 0);
    }

    fn answer_exclusion(&self) {
        self.exclude.send(true).unwrap();
        self.case
            .pump(|case| case.app.with_state(|s| s.hiding_sessions.is_empty()));
    }

    fn assert_off_the_relay(&self) {
        assert_eq!(self.unregisters.load(Ordering::SeqCst), 1);
        assert!(!self.registered.load(Ordering::SeqCst));
        assert!(!self
            .case
            .app
            .with_state(|s| listed_on_relay(&s.local_sessions)));
    }
}

fn listed_on_relay(sessions: &[agent_relay_node::relay::contract::agents::LocalSession]) -> bool {
    sessions
        .iter()
        .any(|s| s.target.id == "x" && s.registration.is_some())
}

fn a_registration_learned_during_an_old_cursor_exclusion_is_turned_off(
    runtime: &tokio::runtime::Runtime,
) {
    let hide = HeldHide::new(runtime, json!(["cursor-cli:x"]), true);
    hide.list_during_exclusion();
    hide.answer_exclusion();
    assert_eq!(
        saved_hidden(&hide.case),
        Some(json!(["cursor-cli:x"])),
        "A chat known to be on the relay keeps its old hide"
    );
    assert_old_cursor_hide_dropped_after_retry(&hide.case);
    hide.assert_off_the_relay();
}

fn a_registration_learned_during_an_exclusion_is_turned_off(runtime: &tokio::runtime::Runtime) {
    let hide = HeldHide::new(runtime, json!(["cursor:x"]), true);
    hide.list_during_exclusion();
    hide.answer_exclusion();
    assert!(
        !hide.case.app.with_state(|s| {
            s.session_query.hidden_confirmed.contains("cursor:x")
                && listed_on_relay(&s.local_sessions)
        }),
        "A hide is not confirmed while the chat is known to be on the relay"
    );
    hide.case.pump(|case| {
        case.app.with_state(|s| {
            s.session_query.hidden_confirmed.contains("cursor:x") && s.hiding_sessions.is_empty()
        })
    });
    hide.case.settle();
    hide.assert_off_the_relay();
    assert!(hide.case.app.session_hidden("cursor:x"));
}

fn a_hide_still_on_the_relay_waits_for_the_backoff(runtime: &tokio::runtime::Runtime) {
    let hide = HeldHide::new(runtime, json!(["cursor:x"]), true);
    hide.list_during_exclusion();
    // The longest backoff: it does not fire while the case runs.
    hide.case
        .app
        .update_state(|s| s.session_query.hidden_retry_attempt = 5);
    hide.answer_exclusion();
    assert!(hide.case.app.with_state(|s| {
        s.session_query.hidden_retry_scheduled
            && s.session_query.hidden_retry_waiting.contains("cursor:x")
            && !s.session_query.hidden_confirmed.contains("cursor:x")
    }));
    for _ in 0..3 {
        let applied = hide.case.app.with_state(|s| s.local_applied);
        hide.case.app.refresh_local();
        hide.case.app.refresh_uploader(true);
        hide.case
            .pump(|case| case.app.with_state(|s| s.local_applied > applied));
    }
    hide.case.settle();
    assert_eq!(hide.unregisters.load(Ordering::SeqCst), 0);
    assert_eq!(cursor_x_exclusions(&hide.case), 1);
    assert!(hide.case.app.with_state(|s| s.hiding_sessions.is_empty()));
}

fn an_old_cursor_hide_is_kept_until_the_relay_has_been_read(runtime: &tokio::runtime::Runtime) {
    let hide = HeldHide::new(runtime, json!(["cursor-cli:x"]), true);
    // The list answer itself turns the chat off: the longest backoff does
    // not fire while the case runs.
    hide.case
        .app
        .update_state(|s| s.session_query.hidden_retry_attempt = 5);
    hide.answer_exclusion();
    hide.case.settle();
    assert_eq!(
        saved_hidden(&hide.case),
        Some(json!(["cursor-cli:x"])),
        "Whether the chat is on the relay is not known yet"
    );
    hide.case.app.refresh_uploader(true);
    hide.case.settle();
    assert_eq!(cursor_x_exclusions(&hide.case), 1);
    hide.list.send(true).unwrap();
    assert_old_cursor_hide_dropped_after_retry(&hide.case);
    hide.assert_off_the_relay();
}

fn an_old_cursor_hide_off_the_relay_is_dropped_by_the_first_list(
    runtime: &tokio::runtime::Runtime,
) {
    let hide = HeldHide::new(runtime, json!(["cursor-cli:x"]), false);
    hide.answer_exclusion();
    hide.case.settle();
    assert_eq!(saved_hidden(&hide.case), Some(json!(["cursor-cli:x"])));
    hide.list.send(true).unwrap();
    assert_old_cursor_hide_dropped_after_retry(&hide.case);
    assert_eq!(hide.unregisters.load(Ordering::SeqCst), 0);
    assert_eq!(
        cursor_x_exclusions(&hide.case),
        1,
        "The exclusion already succeeded"
    );
}

/// A claude.ai chat has no exclusion; its hide only waits for an upload in
/// flight.
fn a_registration_learned_while_a_claude_cloud_hide_waits_is_turned_off(
    runtime: &tokio::runtime::Runtime,
) {
    const KEY: &str = "claude-cloud:session_hidden";
    let registered = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (list, list_held) = tokio::sync::watch::channel(false);
    let (listed, off) = (registered.clone(), registered.clone());
    let case = Case::with(runtime, move |core| {
        core.answer(
            "sessions.list",
            Answer::with(move |_| {
                let mut held = list_held.clone();
                let listed = listed.clone();
                async move {
                    held.wait_for(|released| *released).await.unwrap();
                    let registration = if listed.load(Ordering::SeqCst) {
                        json!({"name":"chat","address":"chat@desk","added_by_session":false,"push":null})
                    } else {
                        Value::Null
                    };
                    Ok(json!({"sessions":[local_session("claude-cloud","session_hidden","Chat",true,registration)]}))
                }
            }),
        );
        core.answer(
            "agents.unregister",
            Answer::with(move |_| {
                off.store(false, Ordering::SeqCst);
                async { Ok(json!({"removed":true})) }
            }),
        );
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| case.app.with_state(|s| s.status.is_some()));
    case.app.update_state(|s| s.busy_uploads.insert(KEY.into()));
    case.app.set_sessions_hidden(vec![KEY.into()], true);
    list.send(true).unwrap();
    let on_relay = |case: &Case| {
        case.app.with_state(|s| {
            s.local_sessions
                .iter()
                .any(|s| s.target.key() == KEY && s.registration.is_some())
        })
    };
    case.pump(on_relay);
    assert!(case.app.with_state(|s| s.hiding_sessions.contains(KEY)));
    case.app.update_state(|s| s.busy_uploads.remove(KEY));
    case.pump(|case| case.app.with_state(|s| !s.hiding_sessions.contains(KEY)));
    assert!(case
        .app
        .with_state(|s| !s.session_query.hidden_confirmed.contains(KEY)));
    case.pump(|case| {
        case.app
            .with_state(|s| s.session_query.hidden_confirmed.contains(KEY))
    });
    assert!(!registered.load(Ordering::SeqCst));
    assert!(!on_relay(&case));
    assert_eq!(case.called("agents.unregister").len(), 1);
    assert!(case.app.session_hidden(KEY));
}

/// What the last connection listed says nothing about this one.
fn an_old_cursor_hide_waits_for_the_relay_again_after_a_reconnect(
    runtime: &tokio::runtime::Runtime,
) {
    let hide = HeldHide::new(runtime, json!(["cursor-cli:x"]), false);
    hide.list.send(true).unwrap();
    hide.case
        .pump(|case| case.app.with_state(|s| s.local_sessions.len() == 1));
    hide.case.settle();
    hide.case.app.on_connection(false, None);
    hide.list.send(false).unwrap();
    hide.registered.store(true, Ordering::SeqCst);
    hide.case.app.on_connection(true, None);
    hide.case
        .app
        .on_status(reader::result::<method::StatusGet>(workspace_snapshot()).unwrap());
    hide.case.app.refresh_uploader(true);
    hide.case.pump(|case| cursor_x_exclusions(case) == 2);
    hide.answer_exclusion();
    hide.case.settle();
    assert_eq!(saved_hidden(&hide.case), Some(json!(["cursor-cli:x"])));
    hide.list.send(true).unwrap();
    assert_old_cursor_hide_dropped_after_retry(&hide.case);
    hide.assert_off_the_relay();
}

/// A stopped managed Grok chat and the same chat open in its own window share
/// the upload key grok:<id>. `stopped` and `open` say which is on the relay.
struct Siblings {
    case: Case,
    on_relay: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

const GROK: &str = "01a190ab-f370-7331-9f9b-5a99d6fecfda";

impl Siblings {
    fn new(runtime: &tokio::runtime::Runtime, registered: &[&str]) -> Siblings {
        let on_relay = Arc::new(std::sync::Mutex::new(
            registered.iter().map(|name| name.to_string()).collect(),
        ));
        let (listed, off): (Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>, _) =
            (on_relay.clone(), on_relay.clone());
        let case = Case::with(runtime, move |core| {
            core.answer("uploader.sessions.query", Answer::Value(json!({"sessions":[],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":0,"next_cursor":null})));
            core.answer(
                "uploader.sessions.exclude",
                Answer::Value(json!({"updated":1})),
            );
            core.answer(
                "sessions.list",
                Answer::with(move |_| {
                    let row = |kind: &str, name: &str, live: bool| {
                        let registration = if listed.lock().unwrap().contains(name) {
                            json!({"name":name,"address":format!("{name}@desk"),"added_by_session":false,"push":null})
                        } else {
                            Value::Null
                        };
                        local_session(kind, GROK, "Chat", live, registration)
                    };
                    let rows = json!({"sessions":[row("grok","stopped",false), row("grok-open","open",true)]});
                    async move { Ok(rows) }
                }),
            );
            core.answer(
                "agents.unregister",
                Answer::with(move |params| {
                    off.lock().unwrap().remove(params["name"].as_str().unwrap());
                    async { Ok(json!({"removed":true})) }
                }),
            );
        });
        case.set_state(workspace_snapshot());
        case.pump(|case| case.app.with_state(|s| s.local_sessions.len() == 2));
        case.settle();
        Siblings { case, on_relay }
    }

    fn key() -> String {
        format!("grok:{GROK}")
    }

    fn unregistered(&self) -> Vec<String> {
        let mut names: Vec<_> = self
            .case
            .called("agents.unregister")
            .iter()
            .map(|params| params["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    fn assert_hidden_off_the_relay(&self, names: &[&str]) {
        self.case.pump(|case| {
            case.app.with_state(|s| {
                s.hiding_sessions.is_empty()
                    && s.session_query.hidden_confirmed.contains(&Siblings::key())
            })
        });
        assert_eq!(*self.on_relay.lock().unwrap(), Default::default());
        assert_eq!(self.unregistered(), names);
        assert!(self.case.app.session_hidden(&Siblings::key()));
        assert!(self
            .case
            .app
            .with_state(|s| s.local_sessions.iter().all(|s| s.registration.is_none())));
    }
}

fn hiding_unregisters_a_stopped_chat_behind_its_open_window(runtime: &tokio::runtime::Runtime) {
    let siblings = Siblings::new(runtime, &["stopped"]);
    siblings
        .case
        .app
        .set_sessions_hidden(vec![Siblings::key()], true);
    siblings.assert_hidden_off_the_relay(&["stopped"]);
}

fn hiding_unregisters_every_chat_with_its_key(runtime: &tokio::runtime::Runtime) {
    let siblings = Siblings::new(runtime, &["open", "stopped"]);
    siblings
        .case
        .app
        .set_sessions_hidden(vec![Siblings::key()], true);
    siblings.assert_hidden_off_the_relay(&["open", "stopped"]);
}

fn a_stopped_chat_back_on_the_relay_unconfirms_its_hide(runtime: &tokio::runtime::Runtime) {
    let siblings = Siblings::new(runtime, &[]);
    siblings
        .case
        .app
        .set_sessions_hidden(vec![Siblings::key()], true);
    siblings.assert_hidden_off_the_relay(&[]);
    siblings.on_relay.lock().unwrap().insert("stopped".into());
    siblings.case.app.refresh_local();
    siblings
        .case
        .pump(|case| !case.called("agents.unregister").is_empty());
    siblings.assert_hidden_off_the_relay(&["stopped"]);
}

fn a_stopped_chat_back_on_the_relay_during_an_exclusion_is_turned_off(
    runtime: &tokio::runtime::Runtime,
) {
    let siblings = Siblings::new(runtime, &["open"]);
    let (release, held) = tokio::sync::watch::channel(false);
    siblings.case.answer(
        "uploader.sessions.exclude",
        Answer::with(move |_| {
            let mut held = held.clone();
            async move {
                held.wait_for(|released| *released).await.unwrap();
                Ok(json!({"updated":1}))
            }
        }),
    );
    let key = Siblings::key();
    siblings
        .case
        .app
        .set_sessions_hidden(vec![key.clone()], true);
    siblings
        .case
        .pump(|case| case.called("uploader.sessions.exclude").len() == 1);
    siblings.on_relay.lock().unwrap().insert("stopped".into());
    siblings.case.app.refresh_local();
    siblings.case.pump(|case| {
        case.app
            .with_state(|s| s.local_sessions.iter().any(|s| s.registration.is_some()))
    });
    release.send(true).unwrap();
    siblings
        .case
        .pump(|case| case.app.with_state(|s| s.hiding_sessions.is_empty()));
    assert!(siblings.case.app.with_state(|s| {
        !s.session_query.hidden_confirmed.contains(&key)
            && s.session_query.hidden_retry_waiting.contains(&key)
    }));
    siblings.assert_hidden_off_the_relay(&["open", "stopped"]);
}

fn a_failed_sibling_returns_the_row_with_an_error(runtime: &tokio::runtime::Runtime) {
    for failing in ["stopped", "open"] {
        let siblings = Siblings::new(runtime, &["open", "stopped"]);
        let off = siblings.on_relay.clone();
        siblings.case.answer(
            "agents.unregister",
            Answer::with(move |params| {
                let name = params["name"].as_str().unwrap().to_owned();
                let failed = name == failing;
                if !failed {
                    off.lock().unwrap().remove(&name);
                }
                async move {
                    if failed {
                        Err(RpcError::new(ErrorKind::Internal, "Relay is unavailable"))
                    } else {
                        Ok(json!({"removed":true}))
                    }
                }
            }),
        );
        siblings
            .case
            .app
            .set_sessions_hidden(vec![Siblings::key()], true);
        siblings
            .case
            .pump(|case| case.app.with_state(|s| s.hiding_sessions.is_empty()));
        assert!(!siblings.case.app.session_hidden(&Siblings::key()));
        assert!(siblings
            .case
            .app
            .with_state(|s| s.upload_errors.contains_key(&Siblings::key())));
        assert_eq!(siblings.unregistered(), ["open", "stopped"]);
        assert!(siblings.case.called("uploader.sessions.exclude").is_empty());
    }
}

fn hiding_waits_for_every_sibling_before_the_exclusion(runtime: &tokio::runtime::Runtime) {
    for slow in ["stopped", "open"] {
        let siblings = Siblings::new(runtime, &["open", "stopped"]);
        let (release, held) = tokio::sync::watch::channel(false);
        let off = siblings.on_relay.clone();
        siblings.case.answer(
            "agents.unregister",
            Answer::with(move |params| {
                let name = params["name"].as_str().unwrap().to_owned();
                let (mut held, off) = (held.clone(), off.clone());
                async move {
                    if name == slow {
                        held.wait_for(|released| *released).await.unwrap();
                    }
                    off.lock().unwrap().remove(&name);
                    Ok(json!({"removed":true}))
                }
            }),
        );
        siblings
            .case
            .app
            .set_sessions_hidden(vec![Siblings::key()], true);
        siblings
            .case
            .pump(|_| siblings.on_relay.lock().unwrap().len() == 1);
        siblings
            .case
            .pump(|case| case.app.with_state(|s| s.busy_targets.len() == 1));
        siblings.case.settle();
        assert!(siblings
            .case
            .app
            .with_state(|s| s.hiding_sessions.contains(&Siblings::key())));
        assert!(siblings.case.called("uploader.sessions.exclude").is_empty());
        release.send(true).unwrap();
        siblings.assert_hidden_off_the_relay(&["open", "stopped"]);
    }
}

/// An old Cursor hide whose exclusion succeeded, off the relay, with every
/// `sessions.list` waiting for a permit; a list fails while `failing`.
struct AwaitedList {
    case: Case,
    permits: Arc<tokio::sync::Semaphore>,
    failing: Arc<std::sync::atomic::AtomicBool>,
}

impl AwaitedList {
    fn new(runtime: &tokio::runtime::Runtime) -> AwaitedList {
        let permits = Arc::new(tokio::sync::Semaphore::new(0));
        let failing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (wait, fails) = (permits.clone(), failing.clone());
        let case = old_cursor_hide(
            runtime,
            Answer::Value(json!({"updated":1})),
            json!(["cursor-cli:x"]),
        );
        case.answer(
            "sessions.list",
            Answer::with(move |_| {
                let (wait, fails) = (wait.clone(), fails.clone());
                async move {
                    wait.acquire().await.unwrap().forget();
                    if fails.load(Ordering::SeqCst) {
                        return Err(RpcError::new(ErrorKind::Internal, "Cannot read sessions"));
                    }
                    Ok(json!({"sessions":[local_session("cursor-cli","x","Chat",true,Value::Null)]}))
                }
            }),
        );
        case.set_state(workspace_snapshot());
        case.pump(|case| {
            cursor_x_exclusions(case) == 1
                && case.app.with_state(|s| {
                    s.hiding_sessions.is_empty()
                        && s.session_query.hidden_excluded.contains("cursor:x")
                })
        });
        AwaitedList {
            case,
            permits,
            failing,
        }
    }

    fn lists(&self) -> usize {
        self.case.called("sessions.list").len()
    }

    /// Every list asked for so far answers, and is not kept.
    fn answer_unkept(&self, before_each: impl Fn(&Case)) {
        self.case.settle();
        let mut answered = 0;
        while answered < self.lists() {
            before_each(&self.case);
            self.permits.add_permits(1);
            answered += 1;
            // Its rerun, if any, is asked for while this settles.
            let end = std::time::Instant::now() + Duration::from_millis(100);
            while std::time::Instant::now() < end {
                dispatch_one();
            }
        }
        assert_eq!(saved_hidden(&self.case), Some(json!(["cursor-cli:x"])));
    }

    fn assert_dropped_by_a_later_read(&self) {
        self.permits.add_permits(100);
        assert_old_cursor_hide_dropped_after_retry(&self.case);
        assert_eq!(cursor_x_exclusions(&self.case), 1);
        // Nothing is read again once the wait is over.
        self.case.settle();
        self.case.pump(|case| {
            case.app
                .with_state(|s| !s.session_query.hidden_retry_scheduled)
        });
        let lists = self.lists();
        self.case.settle();
        assert_eq!(self.lists(), lists);
    }
}

fn an_old_cursor_hide_reads_the_relay_again_after_a_failed_read(runtime: &tokio::runtime::Runtime) {
    let awaited = AwaitedList::new(runtime);
    awaited.failing.store(true, Ordering::SeqCst);
    awaited.answer_unkept(|_| {});
    awaited.failing.store(false, Ordering::SeqCst);
    awaited.assert_dropped_by_a_later_read();
}

fn an_old_cursor_hide_reads_the_relay_again_after_a_discarded_read(
    runtime: &tokio::runtime::Runtime,
) {
    let awaited = AwaitedList::new(runtime);
    // As an acknowledged registration of another chat does.
    awaited.answer_unkept(|case| {
        case.app.update_state(|s| {
            s.local_reads += 1;
            s.local_applied = s.local_reads;
        });
    });
    awaited.assert_dropped_by_a_later_read();
}

fn an_awaited_relay_read_backs_off(runtime: &tokio::runtime::Runtime) {
    let awaited = AwaitedList::new(runtime);
    awaited.failing.store(true, Ordering::SeqCst);
    // The longest backoff: it does not fire while the case runs.
    awaited.case.pump(|case| {
        case.app
            .with_state(|s| !s.session_query.hidden_retry_scheduled)
            || case.app.update_state(|s| {
                s.session_query.hidden_retry_attempt = 5;
                s.session_query.hidden_retry_scheduled
            })
    });
    awaited.permits.add_permits(1000);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < end {
        dispatch_one();
    }
    assert!(
        awaited.lists() <= 4,
        "Failed reads back off: {}",
        awaited.lists()
    );
    assert!(awaited.case.app.with_state(|s| {
        s.session_query.hidden_retry_scheduled && s.session_query.hidden_excluded.len() == 1
    }));
}

fn each_awaited_relay_read_waits_longer(runtime: &tokio::runtime::Runtime) {
    let awaited = AwaitedList::new(runtime);
    awaited.failing.store(true, Ordering::SeqCst);
    awaited.answer_unkept(|_| {});
    awaited.permits.add_permits(1000);
    let asked = awaited.lists();
    awaited.case.pump(|_| awaited.lists() >= asked + 2);
    awaited.case.pump(|case| {
        case.app
            .with_state(|s| s.session_query.hidden_retry_scheduled)
    });
    assert!(awaited
        .case
        .app
        .with_state(|s| s.session_query.hidden_retry_attempt >= 3));
}

fn an_old_cursor_hide_does_not_wait_for_a_list_the_core_lacks(runtime: &tokio::runtime::Runtime) {
    let excluded = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let read = excluded.clone();
    let case = Case::seeded(
        runtime,
        move |core| {
            core.forget("sessions.list");
            core.answer(
                "uploader.sessions.query",
                Answer::with(move |_| {
                    let page = cursor_x_page(!read.load(Ordering::SeqCst));
                    async move { Ok(page) }
                }),
            );
            core.answer(
                "uploader.sessions.exclude",
                recording_exclusion(json!({"updated":1}).into(), excluded),
            );
        },
        Arc::new(FakeService::default()),
        |prefs| {
            prefs
                .set("hiddenSessions.v1", json!(["cursor-cli:x"]))
                .unwrap()
        },
    );
    case.set_state(workspace_snapshot());
    assert_old_cursor_hide_dropped_after_retry(&case);
    assert_eq!(cursor_x_exclusions(&case), 1);
}

fn an_old_cursor_hide_kept_while_signed_out_is_sent_again_after_sign_in(
    runtime: &tokio::runtime::Runtime,
) {
    let registered = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let unregisters = Arc::new(AtomicUsize::new(0));
    let (listed, unregistered, seen) =
        (registered.clone(), registered.clone(), unregisters.clone());
    let case = Case::seeded(
        runtime,
        move |core| {
            core.answer("uploader.sessions.query", Answer::Value(json!({"sessions":[upload_row("cursor","x","Chat","/work/relay",true,"shared")],"local_sessions":[],"revision":42,"unchanged":false,"verification_pending":false,"candidates_scanned":1,"next_cursor":null})));
            core.answer(
                "sessions.list",
                Answer::with(move |_| {
                    let registration = if listed.load(Ordering::SeqCst) {
                        json!({"name":"chat","address":"chat@desk","added_by_session":false,"push":null})
                    } else {
                        Value::Null
                    };
                    async move {
                        Ok(json!({"sessions":[local_session("cursor-cli","x","Chat",true,registration)]}))
                    }
                }),
            );
            core.answer(
                "agents.unregister",
                Answer::with(move |_| {
                    let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
                    if !first {
                        unregistered.store(false, Ordering::SeqCst);
                    }
                    async move {
                        if first {
                            Err(RpcError::new(ErrorKind::Internal, "Relay is unavailable"))
                        } else {
                            Ok(json!({"removed":true}))
                        }
                    }
                }),
            );
            core.answer("uploader.sessions.exclude", json!({"updated":1}));
        },
        Arc::new(FakeService::default()),
        |prefs| {
            prefs
                .set("hiddenSessions.v1", json!(["cursor-cli:x"]))
                .unwrap()
        },
    );
    // Signed out, a local read takes the chat off the relay, which fails:
    // the hide is kept with no retry timer to clear its wait.
    case.app.refresh_local();
    case.pump(|case| {
        unregisters.load(Ordering::SeqCst) == 1
            && case.app.with_state(|s| {
                s.hiding_sessions.is_empty()
                    && !s.session_query.hidden_retry_scheduled
                    && s.session_query.hidden_retry_waiting.contains("cursor:x")
            })
    });
    // Further reads while signed out send nothing.
    for _ in 0..3 {
        let applied = case.app.with_state(|s| s.local_applied);
        case.app.refresh_local();
        case.pump(|case| case.app.with_state(|s| s.local_applied > applied));
    }
    case.settle();
    assert_eq!(unregisters.load(Ordering::SeqCst), 1);
    assert_eq!(cursor_x_exclusions(&case), 0);
    assert_eq!(saved_hidden(&case), Some(json!(["cursor-cli:x"])));
    assert!(case.app.session_hidden("cursor:x"));
    assert!(case.app.with_state(|s| {
        s.hiding_sessions.is_empty()
            && !s.session_query.hidden_retry_scheduled
            && s.session_query.hidden_retry_waiting.contains("cursor:x")
    }));
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        saved_hidden(case) == Some(json!([]))
            && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    case.settle();
    assert_eq!(unregisters.load(Ordering::SeqCst), 2);
    assert_eq!(cursor_x_exclusions(&case), 1);
    assert!(!registered.load(Ordering::SeqCst));
    assert!(!case.app.session_hidden("cursor:x"));
    assert!(case
        .app
        .with_state(|s| !s.upload_errors.contains_key("cursor:x")));
}

fn an_ordinary_hide_still_rolls_back_on_a_failed_exclusion(runtime: &tokio::runtime::Runtime) {
    let case = old_cursor_hide(
        runtime,
        fail(ErrorKind::Internal, "Cannot stop uploads"),
        json!(["cursor-cli:x"]),
    );
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        cursor_x_exclusions(case) == 1
            && case.app.with_state(|s| {
                s.hiding_sessions.is_empty()
                    && s.session_query.hidden_retry_waiting.contains("cursor:x")
            })
    });
    case.app
        .set_sessions_hidden(vec!["codex:other".into()], true);
    case.pump(|case| case.app.with_state(|s| s.hiding_sessions.is_empty()));
    assert!(!case.app.session_hidden("codex:other"));
    assert_eq!(
        case.app
            .with_state(|s| s.upload_errors.get("codex:other").cloned()),
        Some("Could not hide session: Cannot stop uploads".into())
    );
    assert!(case.app.session_hidden("cursor:x"));
    assert_eq!(saved_hidden(&case), Some(json!(["cursor-cli:x"])));
    assert!(case
        .app
        .with_state(|s| !s.upload_errors.contains_key("cursor:x")));
}

fn an_exclusion_reply_after_a_policy_change_keeps_an_old_cursor_hide(
    runtime: &tokio::runtime::Runtime,
) {
    use std::sync::atomic::AtomicU64;
    let policy = Arc::new(AtomicU64::new(10));
    // The first exclusion answers when `held` is notified, the second when
    // `held_again` is.
    let (held, held_again) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let excluded = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (status_revision, release, release_again, seen, shared) = (
        policy.clone(),
        held.clone(),
        held_again.clone(),
        calls.clone(),
        excluded.clone(),
    );
    let case = Case::seeded(
        runtime,
        move |core| {
            core.answer(
                "uploader.sessions.query",
                Answer::with(move |_| {
                    let page = cursor_x_page(!shared.load(Ordering::SeqCst));
                    async move { Ok(page) }
                }),
            );
            core.answer(
                "uploader.status",
                Answer::with(move |_| {
                    let mut status = uploader();
                    status["upload_policy_revision"] =
                        json!(status_revision.load(Ordering::SeqCst));
                    async move { Ok(status) }
                }),
            );
            core.answer(
                "uploader.sessions.exclude",
                recording_exclusion(
                    Answer::with(move |_| {
                        let call = seen.fetch_add(1, Ordering::SeqCst);
                        let held = [&release, &release_again]
                            .get(call)
                            .map(|held| (*held).clone());
                        async move {
                            if let Some(held) = held {
                                held.notified().await;
                            }
                            Ok(json!({"updated":1}))
                        }
                    }),
                    excluded,
                ),
            );
        },
        Arc::new(FakeService::default()),
        |prefs| {
            prefs
                .set("hiddenSessions.v1", json!(["cursor-cli:x"]))
                .unwrap()
        },
    );
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        calls.load(Ordering::SeqCst) == 1
            && case
                .app
                .with_state(|s| s.session_query.upload_policy_revision == Some(10))
    });
    let observed = policy.fetch_add(1, Ordering::SeqCst) + 1;
    case.app.refresh_uploader(false);
    case.pump(|case| {
        case.app
            .with_state(|s| s.session_query.upload_policy_revision == Some(observed as i64))
    });
    held.notify_one();
    // The reply has been handled once the chat is no longer being hidden,
    // or once a session read that followed it has sent the exclusion again
    // under the new policy; that one waits for `held_again`.
    case.pump(|case| {
        calls.load(Ordering::SeqCst) == 2 || case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert!(case
        .app
        .with_state(|s| !s.upload_errors.contains_key("cursor:x")));
    assert_eq!(saved_hidden(&case), Some(json!(["cursor-cli:x"])));
    assert!(case.app.session_hidden("cursor:x"));
    assert!(case
        .app
        .with_state(|s| !s.session_query.hidden_confirmed.contains("cursor:x")));
    held_again.notify_one();
    assert_old_cursor_hide_dropped_after_retry(&case);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

fn an_old_cursor_hide_turns_sharing_off_once_then_shows_and_sharing_can_be_turned_on(
    runtime: &tokio::runtime::Runtime,
) {
    // The exclusion of cursor:x answers only once its row has loaded, so the
    // hide is dropped after the row is there to show with sharing off.
    let held = Arc::new(Notify::new());
    let release = held.clone();
    let case = old_cursor_hide(
        runtime,
        Answer::with(move |params| {
            let wait = params["session_keys"] == json!(["cursor:x"]);
            let held = release.clone();
            async move {
                if wait {
                    held.notified().await;
                }
                Ok(json!({"updated":0}))
            }
        }),
        json!(["cursor-cli:x", "cursor:y", "grok-open:g"]),
    );
    let all = ["cursor:x", "cursor:y", "grok:g"].map(String::from);
    assert_eq!(
        case.app.hidden_sessions(),
        std::collections::BTreeSet::from(all)
    );
    assert_eq!(
        saved_hidden(&case),
        Some(json!(["cursor-cli:x", "cursor:y", "grok-open:g"])),
        "Nothing is rewritten at launch"
    );
    case.set_state(workspace_snapshot());
    case.pump(|case| cursor_x_exclusions(case) == 1 && cursor_x_included(case) == Some(true));
    held.notify_one();
    // The chat shows again with sharing off.
    case.pump(|case| {
        saved_hidden(case) == Some(json!(["cursor:y", "grok:g"]))
            && !case.app.session_hidden("cursor:x")
            && cursor_x_included(case) == Some(false)
            && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert_eq!(cursor_x_exclusions(&case), 1);
    assert!(case.app.session_hidden("cursor:y"));
    // The core now reports sharing on, as after the person turned it on.
    case.core
        .answer("uploader.sessions.query", cursor_x_page(true));
    let before = case.called("uploader.sessions.query").len();
    case.app.refresh_uploader(true);
    case.pump(|case| {
        case.called("uploader.sessions.query").len() > before
            && case.app.with_state(|s| {
                !s.refreshing_sessions
                    && s.sessions
                        .iter()
                        .any(|row| row.session_id == "x" && row.included)
            })
    });
    case.settle();
    assert_eq!(cursor_x_exclusions(&case), 1);
    assert!(case.app.with_state(|s| s
        .sessions
        .iter()
        .any(|row| row.session_id == "x" && row.included)));
}

fn an_old_cursor_hide_stays_while_its_exclusion_waits(runtime: &tokio::runtime::Runtime) {
    let case = old_cursor_hide(
        runtime,
        fail(ErrorKind::Busy, "Session history is preparing."),
        json!(["cursor-cli:x"]),
    );
    case.settle();
    assert!(case.called("uploader.sessions.exclude").is_empty());
    assert!(case.app.session_hidden("cursor:x"));
    assert_eq!(saved_hidden(&case), Some(json!(["cursor-cli:x"])));
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        cursor_x_exclusions(case) >= 1 && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    assert!(case.app.session_hidden("cursor:x"));
    assert_eq!(saved_hidden(&case), Some(json!(["cursor-cli:x"])));
    let saved = saved_hidden(&case).unwrap();
    drop(case);
    let reopened = old_cursor_hide(runtime, Answer::Value(json!({"updated":1})), saved);
    reopened.settle();
    assert!(reopened.app.session_hidden("cursor:x"));
    assert_eq!(saved_hidden(&reopened), Some(json!(["cursor-cli:x"])));
}

fn other_hides_keep_an_old_cursor_hide_in_its_old_form(runtime: &tokio::runtime::Runtime) {
    let case = old_cursor_hide(
        runtime,
        Answer::Value(json!({"updated":1})),
        json!(["cursor-cli:x"]),
    );
    case.app
        .set_sessions_hidden(vec!["codex:other".into()], true);
    case.pump(|case| case.app.with_state(|s| s.hiding_sessions.is_empty()));
    assert_eq!(
        saved_hidden(&case),
        Some(json!(["codex:other", "cursor-cli:x"]))
    );
    assert!(case.app.session_hidden("cursor:x"));
    case.app.set_sessions_hidden(vec!["cursor:x".into()], false);
    assert_eq!(saved_hidden(&case), Some(json!(["codex:other"])));
    assert!(case.called("uploader.sessions.exclude").is_empty());
}

fn agent_search_offers_roster_agents_and_shows_agent_chips(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.pump(|case| case.app.with_state(|s| !s.roster.is_empty()));
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let filters: gtk::MenuButton =
        named(&shell.agent_chats.search_controls, "session-filters").remove(0);
    let popover = filters.popover().unwrap();
    filters.popup();
    // Offered: the choice and its section are shown (the popover itself
    // need not be mapped here).
    let shown = |title: &str| {
        buttons(&popover, title)
            .iter()
            .any(|b| b.get_visible() && b.parent().is_some_and(|p| p.get_visible()))
    };
    // The roster feeds an Agents section, filtered by the prefix after `@`.
    case.app.set_session_search("fix @b");
    case.settle();
    assert!(shown("@builder") && shown("@bos"));
    assert!(
        !shown("@remote"),
        "Only agents starting with the typed prefix"
    );
    assert!(!shown("Codex"), "An @ prefix is not a harness search");
    case.app.set_session_search("fix @");
    case.settle();
    assert!(shown("@remote") && shown("@napper"));
    case.app.set_session_search("fix @bu");
    case.settle();
    buttons(&popover, "@builder")[0].emit_clicked();
    assert_eq!(page.search.text(), "fix @builder ");
    filters.popdown();
    case.pump(|_| !popover.is_visible());

    // Agent tokens become removable chips; only the first one filters.
    let note: gtk::Label =
        named(&shell.agent_chats.search_controls, "session-agent-note").remove(0);
    case.app.set_session_search("@Builder login");
    case.settle();
    assert!(labels(&shell.agent_chats.search_controls).contains(&"@Builder".into()));
    assert!(!note.get_visible());
    case.app.set_session_search("@builder @bos @BUILDER");
    case.settle();
    assert!(note.get_visible());
    assert_eq!(note.text(), "One agent at a time");
    let chip: gtk::Button =
        named(&shell.agent_chats.search_controls, "session-filter-chip-1").remove(0);
    chip.emit_clicked();
    assert_eq!(page.search.text(), "@builder @BUILDER");
    case.settle();
    assert!(!note.get_visible(), "The same agent twice is one agent");
    // A prefix needs three letters or digits before the star.
    case.app.set_session_search("@bu*");
    case.settle();
    assert!(labels(&shell.agent_chats.search_controls).contains(&"@bu* (too short)".into()));
    case.app.set_session_search("@bui*");
    case.settle();
    assert!(labels(&shell.agent_chats.search_controls).contains(&"@bui*".into()));
    // Addresses and a bare @ stay free text: no chip.
    case.app.set_session_search("someone@example.com @");
    case.settle();
    assert!(
        named::<gtk::Button>(&shell.agent_chats.search_controls, "session-filter-chip-0")
            .is_empty()
    );
    // The read API takes agent values up to 200 characters; a longer @word is
    // free text, so it gets no chip.
    let longest = format!("@{}", "a".repeat(200));
    case.app.set_session_search(&longest);
    case.settle();
    assert!(labels(&shell.agent_chats.search_controls).contains(&longest));
    case.app
        .set_session_search(&format!("@{}", "a".repeat(201)));
    case.settle();
    assert!(
        named::<gtk::Button>(&shell.agent_chats.search_controls, "session-filter-chip-0")
            .is_empty()
    );
}

fn agent_prefix_refusals_show_unavailable_without_text_fallback(_: &tokio::runtime::Runtime) {
    use agent_relay_app::models::{LocalSessionQuery, AGENT_PREFIX_UNAVAILABLE};
    // The pipeline's v1 refusals of agentMatch = prefix: prefix search is not
    // available yet, never a silent text search.
    for reason in ["param_agentMatch", "agent_match_not_migrated"] {
        let only = LocalSessionQuery::new("@example*")
            .agent_refusal(501, "unsupported_by_backend", Some(reason), "")
            .unwrap();
        assert_eq!(only.notice, AGENT_PREFIX_UNAVAILABLE, "{reason}");
        assert_eq!(only.free_text, None, "{reason}: no results, no fallback");
        let with_text = LocalSessionQuery::new("@example* fix")
            .agent_refusal(501, "unsupported_by_backend", Some(reason), "")
            .unwrap();
        assert_eq!(with_text.notice, AGENT_PREFIX_UNAVAILABLE, "{reason}");
        assert_eq!(with_text.free_text.as_deref(), Some("fix"), "{reason}");
    }
    // A 400 invalid_request (the 200-character cap) shows the server's message.
    let invalid = LocalSessionQuery::new("@example-agent")
        .agent_refusal(400, "invalid_request", None, "agent is too long")
        .unwrap();
    assert_eq!(invalid.notice, "agent is too long");
    assert_eq!(invalid.free_text, None);
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "next_fetches_bounded_core_pages_and_unhide_preserves_cached_history",
        next_fetches_bounded_core_pages_and_unhide_preserves_cached_history,
    ),
    (
        "replacing_the_sessions_surface_resets_the_pager_without_fetching_history",
        replacing_the_sessions_surface_resets_the_pager_without_fetching_history,
    ),
    (
        "presentation_sizes_and_cached_navigation_never_fetch_older_pages",
        presentation_sizes_and_cached_navigation_never_fetch_older_pages,
    ),
    (
        "an_old_cursor_hide_turns_sharing_off_once_then_shows_and_sharing_can_be_turned_on",
        an_old_cursor_hide_turns_sharing_off_once_then_shows_and_sharing_can_be_turned_on,
    ),
    (
        "an_old_cursor_hide_stays_while_its_exclusion_waits",
        an_old_cursor_hide_stays_while_its_exclusion_waits,
    ),
    (
        "other_hides_keep_an_old_cursor_hide_in_its_old_form",
        other_hides_keep_an_old_cursor_hide_in_its_old_form,
    ),
    (
        "a_failed_exclusion_keeps_an_old_cursor_hide_and_tries_again_later",
        a_failed_exclusion_keeps_an_old_cursor_hide_and_tries_again_later,
    ),
    (
        "a_failed_relay_turn_off_keeps_an_old_cursor_hide_and_tries_again_later",
        a_failed_relay_turn_off_keeps_an_old_cursor_hide_and_tries_again_later,
    ),
    (
        "a_registration_learned_during_an_old_cursor_exclusion_is_turned_off",
        a_registration_learned_during_an_old_cursor_exclusion_is_turned_off,
    ),
    (
        "a_registration_learned_during_an_exclusion_is_turned_off",
        a_registration_learned_during_an_exclusion_is_turned_off,
    ),
    (
        "a_hide_still_on_the_relay_waits_for_the_backoff",
        a_hide_still_on_the_relay_waits_for_the_backoff,
    ),
    (
        "an_old_cursor_hide_is_kept_until_the_relay_has_been_read",
        an_old_cursor_hide_is_kept_until_the_relay_has_been_read,
    ),
    (
        "an_old_cursor_hide_off_the_relay_is_dropped_by_the_first_list",
        an_old_cursor_hide_off_the_relay_is_dropped_by_the_first_list,
    ),
    (
        "a_registration_learned_while_a_claude_cloud_hide_waits_is_turned_off",
        a_registration_learned_while_a_claude_cloud_hide_waits_is_turned_off,
    ),
    (
        "an_old_cursor_hide_waits_for_the_relay_again_after_a_reconnect",
        an_old_cursor_hide_waits_for_the_relay_again_after_a_reconnect,
    ),
    (
        "hiding_unregisters_a_stopped_chat_behind_its_open_window",
        hiding_unregisters_a_stopped_chat_behind_its_open_window,
    ),
    (
        "hiding_unregisters_every_chat_with_its_key",
        hiding_unregisters_every_chat_with_its_key,
    ),
    (
        "a_stopped_chat_back_on_the_relay_unconfirms_its_hide",
        a_stopped_chat_back_on_the_relay_unconfirms_its_hide,
    ),
    (
        "a_stopped_chat_back_on_the_relay_during_an_exclusion_is_turned_off",
        a_stopped_chat_back_on_the_relay_during_an_exclusion_is_turned_off,
    ),
    (
        "a_failed_sibling_returns_the_row_with_an_error",
        a_failed_sibling_returns_the_row_with_an_error,
    ),
    (
        "hiding_waits_for_every_sibling_before_the_exclusion",
        hiding_waits_for_every_sibling_before_the_exclusion,
    ),
    (
        "an_old_cursor_hide_reads_the_relay_again_after_a_failed_read",
        an_old_cursor_hide_reads_the_relay_again_after_a_failed_read,
    ),
    (
        "an_old_cursor_hide_reads_the_relay_again_after_a_discarded_read",
        an_old_cursor_hide_reads_the_relay_again_after_a_discarded_read,
    ),
    (
        "an_awaited_relay_read_backs_off",
        an_awaited_relay_read_backs_off,
    ),
    (
        "each_awaited_relay_read_waits_longer",
        each_awaited_relay_read_waits_longer,
    ),
    (
        "an_old_cursor_hide_does_not_wait_for_a_list_the_core_lacks",
        an_old_cursor_hide_does_not_wait_for_a_list_the_core_lacks,
    ),
    (
        "an_old_cursor_hide_kept_while_signed_out_is_sent_again_after_sign_in",
        an_old_cursor_hide_kept_while_signed_out_is_sent_again_after_sign_in,
    ),
    (
        "an_ordinary_hide_still_rolls_back_on_a_failed_exclusion",
        an_ordinary_hide_still_rolls_back_on_a_failed_exclusion,
    ),
    (
        "an_exclusion_reply_after_a_policy_change_keeps_an_old_cursor_hide",
        an_exclusion_reply_after_a_policy_change_keeps_an_old_cursor_hide,
    ),
    (
        "agent_prefix_refusals_show_unavailable_without_text_fallback",
        agent_prefix_refusals_show_unavailable_without_text_fallback,
    ),
    (
        "agent_search_offers_roster_agents_and_shows_agent_chips",
        agent_search_offers_roster_agents_and_shows_agent_chips,
    ),
    (
        "unhiding_claude_web_session_removes_target_and_history_aliases",
        unhiding_claude_web_session_removes_target_and_history_aliases,
    ),
    (
        "hidden_policy_change_during_held_exclusion_cannot_confirm_old_write",
        hidden_policy_change_during_held_exclusion_cannot_confirm_old_write,
    ),
    (
        "hidden_offpage_policy_change_stops_external_upload_without_idle_queries",
        hidden_offpage_policy_change_stops_external_upload_without_idle_queries,
    ),
    (
        "expired_facet_cursor_restarts_without_another_session_query",
        expired_facet_cursor_restarts_without_another_session_query,
    ),
    (
        "hidden_pending_toggle_survives_disconnect_and_reconciles_after_reconnect",
        hidden_pending_toggle_survives_disconnect_and_reconciles_after_reconnect,
    ),
    (
        "hidden_intent_waits_for_attach_and_busy_history",
        hidden_intent_waits_for_attach_and_busy_history,
    ),
    (
        "hiding_an_offpage_key_stops_upload_once",
        hiding_an_offpage_key_stops_upload_once,
    ),
    (
        "an_earlier_query_response_cannot_replace_the_new_search",
        an_earlier_query_response_cannot_replace_the_new_search,
    ),
];
