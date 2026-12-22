//! The Mac's `SkipPanelCopy` and `SkipPageDescriber` pin the same words.

use super::*;
use agent_relay_node::relay::contract::agents::LocalSession;
use agent_relay_node::relay::store::{SessionKind, Target};

/// The Mac's copy, read from its source so the two cannot drift.
const MAC: &str = include_str!("../../../../macos/Sources/RelayDesktop/SkipPanelModel.swift");

const NOW: i64 = 10 * 24 * 60 * 60 * 1_000;

fn row(id: &str, live: bool) -> LocalSessionRow {
    LocalSessionRow {
        upload: None,
        relay: Some(LocalSession {
            target: Target::new(SessionKind::ClaudeTerminal, id),
            title: format!("Fix {id}\nnow"),
            project: Some("relay-app".into()),
            directory: None,
            live,
            running: Some(live),
            holder: None,
            updated_at_ms: Some(NOW - 5 * 60_000),
            host: None,
            registration: None,
            delivery_wait: None,
            suggested_name: format!("claude-{id}"),
        }),
    }
}

fn entry(kind: &str, role: &str, text: &str) -> LocalTranscriptEntry {
    LocalTranscriptEntry {
        id: text.into(),
        role: role.into(),
        kind: kind.into(),
        text: text.into(),
        image_path: None,
        timestamp_ms: 0,
        truncated: false,
    }
}

#[test]
fn the_copy_matches_the_mac_word_for_word() {
    for (key, value) in [
        ("title", SKIP_TITLE),
        ("settingTitle", SKIP_SETTING_TITLE),
        ("settingDetail", SKIP_SETTING_DETAIL),
        ("environmentOn", SKIP_ENVIRONMENT_ON),
        ("environmentOff", SKIP_ENVIRONMENT_OFF),
        ("collapse", SKIP_COLLAPSE),
        ("expand", SKIP_EXPAND),
        ("fullWindow", SKIP_FULL_WINDOW),
        ("exitFullWindow", SKIP_EXIT_FULL_WINDOW),
        ("refresh", SKIP_REFRESH),
        ("placeholder", SKIP_PLACEHOLDER),
        ("send", SKIP_SEND),
        ("onThisPage", SKIP_ON_THIS_PAGE),
        ("reading", SKIP_READING),
        ("thinking", SKIP_THINKING),
        ("noPage", SKIP_NO_PAGE),
        ("you", SKIP_YOU),
        ("suggestionsTitle", SKIP_SUGGESTIONS_TITLE),
        ("actionsTitle", SKIP_ACTIONS_TITLE),
        ("notFound", SKIP_NOT_FOUND),
        ("about", SKIP_ABOUT),
        ("aboutTitle", SKIP_ABOUT_TITLE),
        ("aboutBody", SKIP_ABOUT_BODY),
        ("abilitiesTitle", SKIP_ABILITIES_TITLE),
        ("examplesTitle", SKIP_EXAMPLES_TITLE),
    ] {
        assert!(
            MAC.contains(&format!("static let {key} = \"{value}\"\n")),
            "the Mac's {key} differs"
        );
    }
    for (_, title, detail) in SKIP_ABILITIES {
        assert!(
            MAC.contains(&format!("\"{title}\", \"{detail}\")")),
            "the Mac's {title} differs"
        );
    }
    for example in SKIP_EXAMPLES {
        assert!(MAC.contains(&format!("\"{example}\"")), "{example}");
    }
    for label in [
        "Open sessions",
        "Open the session",
        "Hide session details",
        "Show session details",
        "Collapse the Orchestrator",
        "Fill the window with the Orchestrator",
        "Show the Orchestrator beside the page",
    ] {
        assert!(MAC.contains(&format!("\"{label}\"")), "{label}");
    }
}

#[test]
fn layouts_are_named_as_the_core_and_the_mac_name_them() {
    for layout in [
        SkipPanelLayout::Collapsed,
        SkipPanelLayout::Expanded,
        SkipPanelLayout::FullWindow,
    ] {
        assert_eq!(SkipPanelLayout::from_name(layout.as_str()), Some(layout));
    }
    assert_eq!(SkipPanelLayout::from_name("huge"), None);
    assert_eq!(SkipPanelLayout::default(), SkipPanelLayout::Expanded);
}

#[test]
fn an_action_says_what_it_opens() {
    let action = |kind, label: Option<&str>| SkipAppAction {
        kind,
        label: label.map(str::to_string),
        session_id: None,
        query: Some("inbox".into()),
        pane: Some("relay".into()),
        show: Some(false),
        layout: Some("full_window".into()),
    };
    let pane = |pane: &str| (pane == "relay").then_some("Messages");
    assert_eq!(
        skip_action_label(&action(SkipAppActionKind::OpenSettings, None), pane),
        "Open Settings › Messages"
    );
    assert_eq!(
        skip_action_label(&action(SkipAppActionKind::SearchSessions, None), pane),
        "Search sessions for “inbox”"
    );
    assert_eq!(
        skip_action_label(&action(SkipAppActionKind::SessionDetails, None), pane),
        "Hide session details"
    );
    assert_eq!(
        skip_action_label(&action(SkipAppActionKind::Panel, None), pane),
        "Fill the window with the Orchestrator"
    );
    assert_eq!(
        skip_action_label(
            &action(SkipAppActionKind::OpenSession, Some("Open fix-ci")),
            pane
        ),
        "Open fix-ci"
    );
    assert_eq!(skip_action_done("Open fix-ci"), "Orchestrator: Open fix-ci");
}

#[test]
fn the_sessions_list_is_described_row_by_row() {
    let rows: Vec<LocalSessionRow> = (0..SKIP_SESSION_ROWS + 2)
        .map(|n| row(&format!("s{n}"), n == 0))
        .collect();
    let page = skip_sessions_page(&rows, "  fix ", NOW);
    assert_eq!(page.key, "sessions|fix");
    assert_eq!(page.title, "Sessions");
    let lines: Vec<&str> = page.text.lines().collect();
    assert_eq!(
        lines[0],
        "Sessions on this computer matching “fix”: 62 listed."
    );
    assert_eq!(
        lines[1],
        format!(
            "- Fix s0 now (claude, project relay-app, running, on the relay, updated 5m ago) [id: {}]",
            rows[0].key()
        )
    );
    assert!(lines[2].contains("not running"));
    assert_eq!(*lines.last().unwrap(), "…and 2 more.");
    assert_eq!(
        skip_sessions_page(&[], "", NOW).text,
        "Sessions on this computer: 0 listed."
    );
}

#[test]
fn a_session_is_described_with_its_latest_lines() {
    let session = row("abc", true);
    let mut entries = vec![
        entry("thinking", "assistant", "hidden"),
        entry("tool_result", "user", "output"),
    ];
    let empty = skip_session_page(&session, &entries);
    assert_eq!(empty.key, format!("session|{}", session.key()));
    assert!(empty
        .text
        .ends_with("\n\nNo transcript lines are shown yet."));
    for n in 0..SKIP_TRANSCRIPT_LINES + 1 {
        entries.push(entry("text", "assistant", &format!("line {n}")));
    }
    entries.push(entry("tool_use", "assistant", "Bash: cargo test"));
    let page = skip_session_page(&session, &entries);
    assert!(page.text.starts_with(&format!(
        "Session: Fix abc now [id: {}]\nHarness: claude\nProject: relay-app\nStatus: running, on the relay\n\nLatest transcript lines:\n",
        session.key()
    )));
    assert!(page.text.ends_with("[tool] Bash: cargo test"));
    // 42 lines shown; the latest 40 are kept.
    assert!(!page.text.contains("[assistant] line 1\n"));
    assert!(page.text.contains("[assistant] line 2\n"));
    assert!(!page.text.contains("hidden") && !page.text.contains("output"));
}

#[test]
fn other_pages_say_what_they_are() {
    let settings = skip_settings_page("relay", "Messages", "How messages reach agents.");
    assert_eq!(settings.key, "settings|relay");
    assert_eq!(settings.title, "Settings › Messages");
    assert_eq!(
        settings.text,
        "Settings › Messages: How messages reach agents."
    );
    assert_eq!(
        skip_settings_page("tools", "Providers", "").text,
        "Settings › Providers"
    );
    let agent = skip_agent_page("remote:skip", "skip", "Cloud · Codex", &[]);
    assert_eq!(agent.key, "agent|remote:skip");
    assert!(agent
        .text
        .starts_with("Conversation with skip [id: remote:skip]\nAbout: Cloud · Codex"));
}

#[test]
fn a_page_is_summarized_once_unless_it_changed_long_after() {
    let page = SkipPageSnapshot::new("sessions|".into(), "Sessions".into(), "now".into());
    assert!(skip_needs_summary(None, &page, NOW));
    let mut thread = SkipPageThread::new("now");
    thread.asking = true;
    assert!(!skip_needs_summary(Some(&thread), &page, NOW));
    thread.asking = false;
    assert!(skip_needs_summary(Some(&thread), &page, NOW));
    thread.error = Some("HTTP 503".into());
    assert!(
        !skip_needs_summary(Some(&thread), &page, NOW),
        "a failure waits for refresh"
    );
    thread.error = None;
    thread.summary = Some("Summary".into());
    thread.summarized_at_ms = Some(NOW);
    assert!(!skip_needs_summary(Some(&thread), &page, NOW));
    let later = NOW + SKIP_STALE_AFTER_MS + 1;
    assert!(
        !skip_needs_summary(Some(&thread), &page, later),
        "unchanged"
    );
    thread.basis = "before".into();
    assert!(skip_needs_summary(Some(&thread), &page, later));
    assert!(
        !skip_needs_summary(Some(&thread), &page, NOW + 1_000),
        "changed, but recently summarized"
    );
}

#[test]
fn suggestions_fall_back_to_examples_under_a_fresh_summary() {
    let mut thread = SkipPageThread::new("rows");
    assert!(thread.shown_suggestions().is_empty());
    thread.summary = Some("Summary".into());
    assert_eq!(
        thread.shown_suggestions(),
        SKIP_EXAMPLES.map(str::to_string)
    );
    thread.turns.push(SkipTurn {
        role: "user".into(),
        content: "Why?".into(),
    });
    assert!(thread.shown_suggestions().is_empty());
    thread.suggestions = vec!["Next?".into()];
    assert_eq!(thread.shown_suggestions(), ["Next?"]);
}

#[test]
fn a_task_card_line_is_not_shown() {
    assert_eq!(skip_visible_text("Hi\nSKIP_APP_TASK {}\n\n"), "Hi");
    assert_eq!(skip_visible_text("Hi\nthere"), "Hi\nthere");
}

fn panel(identity: &str) -> SkipPanelData {
    let mut panel = SkipPanelData::default();
    panel.follow(identity);
    panel.state = Some(
        agent_relay_desktop_core::contract::skip_panel::SkipPanelState {
            available: true,
            backend: Some("local_provider".into()),
            provider: Some("codex".into()),
            enabled: true,
            enabled_by_environment: false,
        },
    );
    panel.page = Some(SkipPageSnapshot::new(
        "sessions|".into(),
        "Sessions".into(),
        "rows".into(),
    ));
    panel
}

#[test]
fn assistant_requires_explicit_verified_local_backend() {
    let mut panel = panel("me");
    assert!(panel.enabled());
    let state = panel.state.as_mut().unwrap();
    state.backend = Some("cloud".into());
    assert!(!panel.enabled());
    panel.state.as_mut().unwrap().backend = Some("local_provider".into());
    panel.state.as_mut().unwrap().provider = Some("unknown".into());
    assert!(!panel.enabled());
    panel.state = Some(
        serde_json::from_value(serde_json::json!({"enabled":true,"enabled_by_environment":false}))
            .unwrap(),
    );
    assert!(
        !panel.available(),
        "an old core's enabled flag admits no assistant"
    );
    assert!(!panel.enabled());
}

fn answer(
    message: &str,
) -> Result<agent_relay_desktop_core::contract::skip_panel::SkipAnswer, String> {
    Ok(agent_relay_desktop_core::contract::skip_panel::SkipAnswer {
        message: message.into(),
        suggestions: vec![],
        actions: vec![],
    })
}

#[test]
fn summarizing_again_keeps_the_pages_questions_and_answers() {
    let mut panel = panel("me");
    let asked = panel.begin_summary().unwrap();
    assert!(panel.begin_summary().is_none(), "one ask at a time");
    panel.summary_answered("me", &asked, answer("First"), NOW);
    let asked = panel.begin_question("Why?").unwrap();
    assert_eq!(asked.turns.len(), 1);
    assert_eq!(asked.turns[0].content, "First");
    panel.question_answered("me", &asked, answer("Because."));

    let asked = panel.begin_summary().unwrap();
    panel.summary_answered("me", &asked, answer("Second"), NOW + 1);
    let thread = panel.thread().unwrap();
    assert_eq!(thread.summary.as_deref(), Some("Second"));
    assert_eq!(thread.summarized_at_ms, Some(NOW + 1));
    let turns: Vec<&str> = thread
        .turns
        .iter()
        .map(|turn| turn.content.as_str())
        .collect();
    assert_eq!(turns, ["Why?", "Because."]);
    assert!(!thread.asking);
}

#[test]
fn another_identity_forgets_every_page_and_drops_answers_asked_before() {
    let mut panel = panel("me");
    let summary = panel.begin_summary().unwrap();
    panel.summary_answered("me", &summary, answer("Mine"), NOW);
    let question = panel.begin_question("Why?").unwrap();
    let verified = panel.state.clone();
    assert!(!panel.follow("me"), "the same person keeps it");
    assert!(panel.follow("someone-else"));
    assert!(panel.thread().is_none());
    assert!(panel
        .question_answered("me", &question, answer("Mine too"))
        .is_empty());
    panel.summary_answered("me", &summary, answer("Mine"), NOW);
    assert!(
        panel.thread().is_none(),
        "nothing of the last person's lands"
    );
    assert!(
        !panel.enabled(),
        "a new owner waits for fresh provider availability"
    );
    assert!(panel.begin_summary().is_none());
    panel.state = verified;
    assert!(
        panel.begin_summary().is_some(),
        "a fresh local capability permits the next owner"
    );
}

#[test]
fn a_failed_question_is_taken_back_and_actions_are_noted() {
    let mut panel = panel("me");
    let asked = panel.begin_question("Why?").unwrap();
    assert!(asked.turns.is_empty());
    panel.question_answered("me", &asked, Err("HTTP 503".into()));
    let thread = panel.thread().unwrap();
    assert!(thread.turns.is_empty());
    assert_eq!(thread.error.as_deref(), Some("HTTP 503"));
    let action = SkipAppAction {
        kind: SkipAppActionKind::OpenSessions,
        label: None,
        session_id: None,
        query: None,
        pane: None,
        show: None,
        layout: None,
    };
    panel
        .threads
        .get_mut("sessions|")
        .unwrap()
        .actions
        .push(action.clone());
    panel.note_action("sessions|", &action, None);
    assert_eq!(panel.thread().unwrap().done, [SKIP_NOT_FOUND]);
    assert_eq!(
        panel.thread().unwrap().actions.len(),
        1,
        "offered until it runs"
    );
    panel.note_action(
        "sessions|",
        &action,
        Some(skip_action_done("Open sessions")),
    );
    assert_eq!(panel.thread().unwrap().done[1], "Orchestrator: Open sessions");
    assert!(panel.thread().unwrap().actions.is_empty());
}

#[test]
fn an_idle_sessions_page_is_not_summarized_again_as_time_passes() {
    let rows = vec![row("s0", true), row("s1", false)];
    let first = skip_sessions_page(&rows, "", NOW);
    let mut thread = SkipPageThread::new(&first.text);
    thread.basis = first.basis.clone();
    thread.summary = Some("Summary".into());
    thread.summarized_at_ms = Some(NOW);
    // Ten minutes on, the ages read differently but nothing changed.
    let later = NOW + 2 * SKIP_STALE_AFTER_MS;
    let idle = skip_sessions_page(&rows, "", later);
    assert_ne!(idle.text, first.text, "the ages moved on");
    assert_eq!(idle.basis, first.basis);
    assert!(!skip_needs_summary(Some(&thread), &idle, later));
    // A session that really changed is summarized again.
    let changed = skip_sessions_page(&[row("s0", false), row("s1", false)], "", later);
    assert!(skip_needs_summary(Some(&thread), &changed, later));
}

#[test]
fn a_failed_first_summary_is_tried_again_on_a_backoff_or_a_change() {
    let page = SkipPageSnapshot::new("sessions|".into(), "Sessions".into(), "rows".into());
    let mut thread = SkipPageThread::new("rows");
    thread.error = Some("HTTP 503".into());
    thread.failures = 1;
    thread.failed_at_ms = Some(NOW);
    assert!(!skip_needs_summary(Some(&thread), &page, NOW + 1_000));
    assert!(skip_needs_summary(
        Some(&thread),
        &page,
        NOW + SKIP_RETRY_FIRST_MS
    ));
    // Each failure in a row doubles the wait, up to the stale period.
    thread.failures = 3;
    assert!(!skip_needs_summary(
        Some(&thread),
        &page,
        NOW + 3 * SKIP_RETRY_FIRST_MS
    ));
    assert!(skip_needs_summary(
        Some(&thread),
        &page,
        NOW + 4 * SKIP_RETRY_FIRST_MS
    ));
    assert_eq!(skip_retry_after_ms(30), SKIP_STALE_AFTER_MS);
    // A page that changed is tried at once.
    let changed = SkipPageSnapshot::new("sessions|".into(), "Sessions".into(), "new rows".into());
    assert!(skip_needs_summary(Some(&thread), &changed, NOW + 1_000));
}

#[test]
fn home_questions_follow_the_conversation() {
    let starters = home_questions(true, &[]);
    assert_eq!(
        starters
            .iter()
            .map(|q| q.label.as_str())
            .collect::<Vec<_>>(),
        [
            "What did my agents finish today?",
            "What did the agents get done this week?",
            "Where are agents stuck right now?",
            "Which agents ran into each other?",
            "What's running on my other machines?",
        ]
    );
    // Skip has no cost data, so spend is not offered.
    assert!(!starters.iter().any(|q| q.label.contains("cost")));
    let machines: Vec<_> = starters.iter().filter(|q| q.other_machines).collect();
    assert_eq!(machines.len(), 1);
    assert_eq!(
        machines[0].prompt,
        crate::models::HOME_OTHER_MACHINES_PROMPT
    );
    assert!(starters
        .iter()
        .filter(|q| !q.other_machines)
        .all(|q| q.prompt == q.label));
    assert_eq!(
        home_questions(false, &["Which ones?".into()])[0].prompt,
        "Which ones?"
    );
    assert_eq!(
        home_questions(false, &[])
            .iter()
            .map(|q| q.label.as_str())
            .collect::<Vec<_>>(),
        ["What needs me next?", "Where are agents stuck right now?"]
    );
}

#[test]
fn orchestrator_durations_read_like_the_mac() {
    assert_eq!(orchestrator_duration(0), "0s");
    assert_eq!(orchestrator_duration(4_900), "4s");
    assert_eq!(orchestrator_duration(65_000), "1m 05s");
    assert_eq!(orchestrator_duration(3_725_000), "1h 02m");
    assert_eq!(orchestrator_duration(-3_000), "0s");
    assert_eq!(orchestrator_worked_for(12_000), "Worked for 12s");
}
