//! Sessions' Topics from the pipeline's work groups
//! (`ui/work_group_topics.rs`): listed only when `work_groups.read`
//! succeeded for the person signed in, in the Mac's `WorkGroupTopicRow`
//! layout and words; unavailable, refused or inconsistent, Topics lists
//! the local session table and nothing wider.

use super::pages::named;
use super::*;
use agent_relay_app::models::{
    AGENT_CHATS_TOPICS, HOME_NOT_ON_THIS_COMPUTER, TOPICS_FROM_PIPELINE, TOPICS_FROM_SKIP,
    TOPICS_NO_MATCH, WORK_GROUP_COMPLETED, WORK_GROUP_SUGGESTED, WORK_GROUP_UNTITLED,
};

const READ: &str = "work_groups.read";
/// The workspace `fake_core::signed_in` signs in to.
const WORKSPACE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const EXPORT: &str = "Review the export changes";
const IMPORT: &str = "Tidy the import notes";
const SKIP_PROJECT: &str = "Billing cleanup";

fn member(source: &str, id: &str, name: Value, presence: Value) -> Value {
    json!({"session": {"source": source, "sessionId": id}, "displayName": name, "presence": presence})
}

fn group(id: &str, kind: &str, summary: Value, state: &str, members: Vec<Value>) -> Value {
    json!({"id": id, "kind": kind, "summary": summary, "state": state,
           "memberCount": members.len(), "members": members, "edges": [],
           "pullRequests": [], "decisions": []})
}

fn page(workspace: &str, groups: Vec<Value>) -> Value {
    json!({"contract": "session-intel-work-groups/1", "workspace": workspace,
           "snapshotId": "snapshot-1", "asOf": "2000-01-01T00:01:00Z",
           "groups": groups, "nextCursor": null})
}

/// Seen a minute ago, lapsing `seconds` from now.
fn present_for(seconds: i64) -> Value {
    let now = chrono::Utc::now();
    json!({"observedAt": (now - chrono::Duration::seconds(60)).to_rfc3339(),
           "expiresAt": (now + chrono::Duration::seconds(seconds)).to_rfc3339()})
}

/// Finished work, suggested untitled work, then open work with a pull
/// request, an open request and a spawned session: the pipeline's order,
/// not the list's.
fn groups() -> Vec<Value> {
    let mut export = group(
        "explicit.export",
        "explicit",
        json!(EXPORT),
        "open",
        vec![
            // `codex:one` is a session on this computer.
            member("codex", "one", json!("Lead session"), Value::Null),
            member(
                "claude",
                "elsewhere",
                json!("Spawned helper"),
                present_for(3600),
            ),
            member("codex", "unnamed", Value::Null, Value::Null),
        ],
    );
    export["edges"] = json!([
        {"kind": "spawn", "from": {"source": "codex", "sessionId": "one"},
         "to": {"source": "claude", "sessionId": "elsewhere"}},
    ]);
    export["pullRequests"] = json!([
        {"repository": "example/demo", "number": 7},
        {"repository": "example/demo", "number": 11},
    ]);
    export["decisions"] = json!([
        {"id": "decision-1", "status": "pending"},
        {"id": "decision-2", "status": "resolved"},
    ]);
    vec![
        group(
            "explicit.import",
            "explicit",
            json!(IMPORT),
            "completed",
            vec![member(
                "codex",
                "import-a",
                json!("Import session"),
                Value::Null,
            )],
        ),
        group(
            "suggested.similar",
            "suggested",
            Value::Null,
            "unknown",
            vec![member(
                "grok",
                "similar-a",
                json!("Similar session"),
                Value::Null,
            )],
        ),
        export,
    ]
}

fn read(groups: Vec<Value>) -> Value {
    check::<agent_relay_desktop_core::contract::method::WorkGroupsRead>(fake_core::work_groups(&[
        page(WORKSPACE, groups),
    ]))
}

/// One of Skip's projects, which Topics falls back to.
fn skip_projects() -> Value {
    check::<agent_relay_desktop_core::contract::method::ChatProjects>(json!({
        "durable": true, "error": null, "stale": false, "refreshing": false,
        "report": {
            "generated_at": "2000-01-01T00:00:00Z",
            "briefing": {"headline": "", "stuck": [], "moving": [], "ready": []},
            "projects": [{
                "id": "project-1", "name": SKIP_PROJECT, "summary": "Old invoices.",
                "state": "working", "next": null, "repositories": [], "last_active_at": null,
                "sessions": [],
            }],
        },
    }))
}

/// Signed in, on Sessions with Topics chosen.
fn topics(runtime: &tokio::runtime::Runtime, prepare: impl FnOnce(&FakeCore)) -> Case {
    let case = Case::with(runtime, |core| {
        core.answer("chat.projects", skip_projects());
        prepare(core);
    });
    case.sign_in();
    let shell = case.app.shell().unwrap();
    assert_eq!(
        case.app.session_view_configuration().grouping,
        5,
        "By thread is the default"
    );
    case.pump(|case| !case.called(READ).is_empty() || !case.app.bridge().offers(READ));
    case.settle();
    case
}

fn shown(case: &Case) -> Vec<String> {
    labels(&case.app.shell().unwrap().agent_chats.root)
}

fn says(case: &Case, words: &str) -> bool {
    shown(case).iter().any(|label| label == words)
}

fn search(case: &Case, words: &str) {
    case.app.set_session_search(words);
    case.settle();
}

fn header(case: &Case, group: &str) -> gtk::Button {
    let root = case.app.shell().unwrap().agent_chats.root.clone();
    named::<gtk::Button>(&root, &format!("work-group {group}"))
        .pop()
        .unwrap_or_else(|| panic!("no work group {group} among {:?}", shown(case)))
}

fn session(case: &Case, key: &str) -> gtk::Button {
    let root = case.app.shell().unwrap().agent_chats.root.clone();
    named::<gtk::Button>(&root, &format!("work-group-session {key}"))
        .pop()
        .or_else(|| {
            named::<gtk::Button>(&root, &format!("agent-chat {}", key.replace('/', ":"))).pop()
        })
        .unwrap_or_else(|| panic!("no session {key} among {:?}", shown(case)))
}

/// Reads again, as showing Sessions does, and waits for the answer.
fn read_again(case: &Case) {
    let before = case.called(READ).len();
    case.app.refresh_page();
    case.pump(|case| case.called(READ).len() > before);
    case.settle();
}

fn topics_list_the_work_groups_read_for_the_person(runtime: &tokio::runtime::Runtime) {
    let case = topics(runtime, |core| core.answer(READ, read(groups())));
    case.pump(|case| says(case, EXPORT));
    assert_eq!(case.called(READ), [json!({})]);
    let all = shown(&case);
    assert!(says(&case, TOPICS_FROM_PIPELINE), "{all:?}");
    assert!(
        !says(&case, TOPICS_FROM_SKIP) && !says(&case, SKIP_PROJECT),
        "{all:?}"
    );

    // Open requests first, finished work last; otherwise the pipeline's order.
    let at = |words: &str| {
        all.iter()
            .position(|label| label == words)
            .unwrap_or_else(|| panic!("{words} is not among {all:?}"))
    };
    assert!(at(EXPORT) < at(WORK_GROUP_UNTITLED) && at(WORK_GROUP_UNTITLED) < at(IMPORT));

    // The open group's row: summary, pull requests, sessions, who is
    // active, and the requests still open.
    let export = header(&case, "explicit.export");
    assert_eq!(
        labels(&export),
        [
            EXPORT,
            "example/demo#7, example/demo#11",
            "3 sessions",
            "1 active",
            "1"
        ]
    );
    let mut hints = Vec::new();
    walk(export.upcast_ref(), &mut |widget| {
        hints.extend(widget.tooltip_text())
    });
    assert!(
        hints.iter().any(|hint| hint == "1 open request"),
        "{hints:?}"
    );
    assert_eq!(
        labels(&header(&case, "suggested.similar")),
        [WORK_GROUP_UNTITLED, WORK_GROUP_SUGGESTED, "1 session"]
    );
    assert_eq!(
        labels(&header(&case, "explicit.import")),
        [IMPORT, WORK_GROUP_COMPLETED, "1 session"]
    );

    // A topic opens to its sessions, indented under their spawner.
    assert!(says(&case, "API work"), "Threads start expanded");
    export.emit_clicked();
    case.settle();
    assert!(!says(&case, "Spawned helper"), "Collapse hides members");
    export.emit_clicked();
    case.settle();
    for name in ["API work", "Spawned helper", "codex session"] {
        assert!(says(&case, name), "{name} in {:?}", shown(&case));
    }
    let indent = |key: &str| {
        let row = session(&case, key);
        let base = if row.widget_name().starts_with("work-group-session ") {
            6
        } else {
            0
        };
        row.child().unwrap().margin_start() - base
    };
    assert!(indent("claude/elsewhere") > indent("codex/one"));
    assert_eq!(indent("codex/unnamed"), indent("codex/one"));
    let dots = |button: &gtk::Button| {
        let mut dots = 0;
        walk(button.upcast_ref(), &mut |widget| {
            dots += usize::from(widget.has_css_class("dot-green"))
        });
        dots
    };
    assert_eq!(dots(&session(&case, "claude/elsewhere")), 1);
    assert_eq!(dots(&session(&case, "codex/one")), 0);

    // A search narrows by summary or pull request.
    search(&case, "DEMO#11");
    assert!(says(&case, EXPORT) && !says(&case, IMPORT));
    search(&case, "no such topic");
    assert!(says(&case, TOPICS_NO_MATCH) && !says(&case, EXPORT));
    search(&case, "");
    assert!(says(&case, EXPORT) && says(&case, IMPORT));

    // A session that is not on this computer says so; one that is opens.
    session(&case, "claude/elsewhere").emit_clicked();
    case.settle();
    assert!(says(&case, HOME_NOT_ON_THIS_COMPUTER));
    assert_eq!(case.app.page(), Page::Sessions);
    session(&case, "codex/one").emit_clicked();
    case.pump(|case| case.app.page() == Page::Chat);
}

fn topics_from_the_pipeline_may_be_empty(runtime: &tokio::runtime::Runtime) {
    let case = topics(runtime, |core| core.answer(READ, read(Vec::new())));
    case.pump(|case| {
        says(
            case,
            "Task grouping is not available yet. Your sessions are listed below.",
        )
    });
    assert!(!says(&case, TOPICS_FROM_PIPELINE));
    assert!(!says(&case, "Other sessions"));
    assert!(!says(&case, SKIP_PROJECT));
}

/// A core without the method, an unavailable or refused read, and pages
/// that are not one traversal for this workspace all show the ordinary session table.
fn topics_fall_back_to_sessions_when_work_groups_cannot_be_read(runtime: &tokio::runtime::Runtime) {
    let answers: [(&str, Option<Value>); 5] = [
        ("a core without the method", None),
        (
            "unavailable",
            Some(fake_core::no_work_groups("unavailable", "Not served here.")),
        ),
        (
            "denied",
            Some(fake_core::no_work_groups("denied", "Not a member.")),
        ),
        (
            "another workspace's pages",
            Some(fake_core::work_groups(&[page(
                "another-workspace",
                groups(),
            )])),
        ),
        (
            "a group repeated across pages",
            Some(fake_core::work_groups(&[
                page(WORKSPACE, groups()),
                page(WORKSPACE, groups()),
            ])),
        ),
    ];
    for (name, answer) in answers {
        let offered = answer.is_some();
        let case = topics(runtime, |core| {
            if let Some(answer) = answer {
                core.answer(READ, answer);
            }
        });
        case.pump(|case| case.called(READ).len() == usize::from(offered));
        case.settle();
        let all = shown(&case);
        assert!(
            says(
                &case,
                "Task grouping is not available yet. Your sessions are listed below."
            ),
            "{name}: {all:?}"
        );
        assert!(
            says(&case, "Fix login") && !says(&case, SKIP_PROJECT),
            "{name}: {all:?}"
        );
        assert!(
            case.called("chat.projects").is_empty(),
            "No workspace Skip fallback"
        );
        assert!(
            !says(&case, TOPICS_FROM_PIPELINE) && !says(&case, EXPORT),
            "{name}: {all:?}"
        );
        assert!(
            case.app
                .with_state(|state| state.work_groups.topics.is_none()),
            "{name}"
        );
    }
}

/// An outage keeps what is shown; a refusal drops it and lists ordinary sessions.
fn an_outage_and_a_refusal_both_show_unavailable(runtime: &tokio::runtime::Runtime) {
    let case = topics(runtime, |core| core.answer(READ, read(groups())));
    case.pump(|case| says(case, EXPORT));
    case.answer(
        READ,
        Answer::fail(ErrorKind::CloudFailed, "Agent Relay Cloud is unreachable."),
    );
    read_again(&case);
    assert!(
        !says(&case, EXPORT)
            && says(
                &case,
                "Task grouping is not available yet. Your sessions are listed below."
            ),
        "{:?}",
        shown(&case)
    );
    case.answer(READ, fake_core::no_work_groups("denied", "Not a member."));
    read_again(&case);
    case.pump(|case| {
        says(
            case,
            "Task grouping is not available yet. Your sessions are listed below.",
        )
    });
    assert!(
        !says(&case, SKIP_PROJECT) && !says(&case, EXPORT),
        "{:?}",
        shown(&case)
    );
}

/// A session's presence lapses at its expiry, without another read.
fn a_topics_presence_lapses_at_its_expiry(runtime: &tokio::runtime::Runtime) {
    let present = |seconds| {
        let members = vec![member(
            "codex",
            "one",
            json!("Lead session"),
            present_for(seconds),
        )];
        read(vec![group(
            "explicit.export",
            "explicit",
            json!(EXPORT),
            "open",
            members,
        )])
    };
    // The presence's clock starts once the app has started and drawn the
    // topics, so a slow start cannot spend it before it is first shown.
    let case = topics(runtime, |core| core.answer(READ, present(-1)));
    case.pump(|case| says(case, EXPORT));
    assert!(says(&case, "1 session"), "{:?}", shown(&case));
    case.answer(READ, present(3));
    let before = case.called(READ).len();
    case.app.refresh_page();
    case.pump(|case| case.called(READ).len() > before && says(case, "1 active"));
    let reads = case.called(READ).len();
    // The panel checks every 30 seconds; a redraw is that check.
    case.pump(|case| {
        case.app.render_page();
        !says(case, "1 active")
    });
    assert!(says(&case, "1 session"));
    assert_eq!(case.called(READ).len(), reads);
}

/// Another workspace never sees the last one's work groups.
fn another_workspace_never_sees_the_last_ones_work_groups(runtime: &tokio::runtime::Runtime) {
    let case = topics(runtime, |core| core.answer(READ, read(groups())));
    case.pump(|case| says(case, EXPORT));
    let reads = case.called(READ).len();
    let mut next = workspace_snapshot();
    next["account"]["workspace_id"] = json!("another-workspace");
    case.set_state(next);
    case.pump(|case| {
        case.app.with_state(|state| {
            state.account().workspace_id.as_deref() == Some("another-workspace")
        })
    });
    case.app.go(Page::Sessions);
    // The core still answers with the last workspace's pages.
    case.pump(|case| case.called(READ).len() > reads);
    case.settle();
    assert!(
        !says(&case, EXPORT) && !says(&case, TOPICS_FROM_PIPELINE),
        "{:?}",
        shown(&case)
    );
    assert!(case
        .app
        .with_state(|state| state.work_groups.topics.is_none()));
}

fn negotiated_v2_labels_are_shown_only_with_the_core_marker(runtime: &tokio::runtime::Runtime) {
    let mut page: Value = serde_json::from_str(include_str!(
        "../../../shared/work-groups/v2-a-exact-labelled.json"
    ))
    .unwrap();
    page["workspace"] = json!(WORKSPACE);
    let now = chrono::Utc::now();
    page["asOf"] = json!(now.to_rfc3339());
    page["groups"][0]["generation"]["generatedAt"] =
        json!((now - chrono::Duration::minutes(1)).to_rfc3339());
    page["groups"][0]["generation"]["expiresAt"] =
        json!((now + chrono::Duration::hours(1)).to_rfc3339());
    let title = page["groups"][0]["title"].as_str().unwrap().to_owned();
    let summary = page["groups"][0]["generatedSummary"]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let answer = check::<agent_relay_desktop_core::contract::method::WorkGroupsRead>(json!({
        "negotiated_contract":2, "outcome":"ok", "pages":[page], "reason":null
    }));
    let case = topics(runtime, |core| core.answer(READ, answer.clone()));
    case.pump(|case| says(case, &title) && says(case, &summary));
    assert!(says(&case, "3 sessions"));
    let mut off = answer.clone();
    off["pages"][0]["labels"]["state"] = json!("off");
    case.core.answer(READ, off);
    read_again(&case);
    case.pump(|case| !says(case, &title) && !says(case, &summary));
    assert!(says(&case, WORK_GROUP_UNTITLED) && says(&case, "3 sessions"));
    case.core.answer(READ, answer.clone());
    read_again(&case);
    case.pump(|case| says(case, &title) && says(case, &summary));
    let mut unmarked = answer;
    unmarked
        .as_object_mut()
        .unwrap()
        .remove("negotiated_contract");
    case.core.answer(READ, unmarked);
    read_again(&case);
    case.pump(|case| !says(case, &title) && !says(case, &summary));
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "negotiated_v2_labels_are_shown_only_with_the_core_marker",
        negotiated_v2_labels_are_shown_only_with_the_core_marker,
    ),
    (
        "topics_list_the_work_groups_read_for_the_person",
        topics_list_the_work_groups_read_for_the_person,
    ),
    (
        "topics_from_the_pipeline_may_be_empty",
        topics_from_the_pipeline_may_be_empty,
    ),
    (
        "topics_fall_back_to_sessions_when_work_groups_cannot_be_read",
        topics_fall_back_to_sessions_when_work_groups_cannot_be_read,
    ),
    (
        "an_outage_and_a_refusal_both_show_unavailable",
        an_outage_and_a_refusal_both_show_unavailable,
    ),
    (
        "a_topics_presence_lapses_at_its_expiry",
        a_topics_presence_lapses_at_its_expiry,
    ),
    (
        "another_workspace_never_sees_the_last_ones_work_groups",
        another_workspace_never_sees_the_last_ones_work_groups,
    ),
];
