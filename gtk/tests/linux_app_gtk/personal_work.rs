//! Home's Your work (`ui/home.rs`, `models/personal_work.rs`): nothing is
//! read or shown until the work groups are attested as the person's, which
//! the core does not do today; attested, every session is listed, read-only,
//! and only a session on this computer opens. The Mac's `HomePersonalWork`
//! is the reference, word for word.

use super::pages::named;
use super::*;
use agent_relay_app::models::{
    WorkGroupsScope, PERSONAL_WORK_EMPTY, PERSONAL_WORK_OWNER_NOT_ATTESTED, PERSONAL_WORK_TITLE,
    PERSONAL_WORK_UNAVAILABLE_READ, PERSONAL_WORK_UNAVAILABLE_SCOPE,
};

const READ: &str = "work_groups.read";
/// The workspace `fake_core::signed_in` signs in to.
const WORKSPACE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const EXPORT: &str = "Review the export changes";

fn member(source: &str, id: &str, name: &str) -> Value {
    json!({"session": {"source": source, "sessionId": id}, "displayName": name, "presence": null})
}

fn pages(groups: Vec<Value>) -> Value {
    check::<agent_relay_desktop_core::contract::method::WorkGroupsRead>(fake_core::work_groups(&[json!({
        "contract": "session-intel-work-groups/1", "workspace": WORKSPACE,
        "snapshotId": "snapshot-1", "asOf": "2000-01-01T00:01:00Z",
        "groups": groups, "nextCursor": null,
    })]))
}

/// One open group: `codex:one` is a session on this computer, the spawned
/// `claude:elsewhere` is not.
fn answer() -> Value {
    let members = vec![
        member("codex", "one", "Lead session"),
        member("claude", "elsewhere", "Spawned helper"),
    ];
    let group = json!({
        "id": "explicit.export", "kind": "explicit", "summary": EXPORT, "state": "open",
        "memberCount": members.len(), "members": members,
        "edges": [{"kind": "spawn", "from": {"source": "codex", "sessionId": "one"},
                   "to": {"source": "claude", "sessionId": "elsewhere"}}],
        "pullRequests": [], "decisions": [],
    });
    pages(vec![group])
}

fn no_projects() -> Value {
    check::<agent_relay_desktop_core::contract::method::ChatProjects>(json!({
        "durable": true, "error": null, "stale": false, "refreshing": false,
        "report": {
            "generated_at": "2000-01-01T00:00:00Z",
            "briefing": {"headline": "", "stuck": [], "moving": [], "ready": []},
            "projects": [],
        },
    }))
}

/// Signed in, on Home, with `read` answering `work_groups.read`.
fn home(runtime: &tokio::runtime::Runtime, read: Value) -> Case {
    let case = Case::with(runtime, |core| {
        core.answer("chat.projects", no_projects());
        core.answer(READ, read);
    });
    case.sign_in_home();
    case.app.go(Page::Home);
    case.settle();
    case
}

fn root(case: &Case) -> gtk::ScrolledWindow {
    case.app.shell().unwrap().home.root.clone()
}

fn shown(case: &Case) -> Vec<String> {
    labels(&root(case))
}

fn says(case: &Case, words: &str) -> bool {
    shown(case).iter().any(|label| label == words)
}

/// Attests the work groups as the person's and shows Home again.
fn attest(case: &Case) {
    case.app.update_state(|state| state.work_groups_scope = Some(WorkGroupsScope::Person));
    case.app.refresh_page();
}

fn your_work_waits_for_an_attested_scope(runtime: &tokio::runtime::Runtime) {
    let case = home(runtime, answer());
    case.pump(|case| says(case, PERSONAL_WORK_TITLE));
    assert!(says(&case, PERSONAL_WORK_UNAVAILABLE_SCOPE), "{:?}", shown(&case));
    case.app.refresh_page();
    case.settle();
    assert!(case.called(READ).is_empty(), "nothing is read without an attestation");
    assert!(!says(&case, EXPORT));
}

fn attested_work_lists_every_session_and_opens_only_this_computers(runtime: &tokio::runtime::Runtime) {
    let case = home(runtime, answer());
    attest(&case);
    case.pump(|case| says(case, EXPORT));
    assert_eq!(case.called(READ), [json!({})]);
    let all = shown(&case);
    assert!(!says(&case, PERSONAL_WORK_UNAVAILABLE_SCOPE), "{all:?}");
    // Both sessions are listed, the spawned one indented under its spawner.
    assert!(says(&case, "Lead session") && says(&case, "Spawned helper"), "{all:?}");
    let local = named::<gtk::Button>(&root(&case), "personal-work-session codex/one");
    assert_eq!(local.len(), 1, "the session on this computer opens");
    assert!(named::<gtk::Button>(&root(&case), "personal-work-session claude/elsewhere").is_empty());
    let elsewhere = named::<gtk::Box>(&root(&case), "personal-work-session claude/elsewhere");
    let elsewhere = elsewhere.first().expect("the other session stays listed");
    let words = labels(elsewhere);
    assert!(
        words.iter().any(|w| w == "Spawned helper") && words.iter().any(|w| w == PERSONAL_WORK_OWNER_NOT_ATTESTED),
        "{words:?}"
    );
    assert!(elsewhere.margin_start() > local[0].child().unwrap().margin_start());
    local[0].emit_clicked();
    case.pump(|case| case.app.page() == Page::Chat);
    let selected = case.app.shell().unwrap().pages.chat.selected.borrow().clone();
    assert_eq!(selected.as_deref(), Some("history:codex:one"), "the session on this computer is the one opened");
}

fn attested_work_without_groups_says_so(runtime: &tokio::runtime::Runtime) {
    let case = home(runtime, pages(Vec::new()));
    attest(&case);
    case.pump(|case| says(case, PERSONAL_WORK_EMPTY));
    assert!(!says(&case, PERSONAL_WORK_UNAVAILABLE_SCOPE), "{:?}", shown(&case));
}

/// A read that fails says so instead of waiting, and the next answer shows
/// the work.
fn a_failed_read_says_so_until_one_succeeds(runtime: &tokio::runtime::Runtime) {
    let case = home(runtime, answer());
    case.answer(READ, Answer::fail(ErrorKind::CloudFailed, "Agent Relay Cloud is unreachable."));
    attest(&case);
    case.pump(|case| says(case, PERSONAL_WORK_UNAVAILABLE_READ));
    case.answer(READ, answer());
    case.app.refresh_page();
    case.pump(|case| says(case, EXPORT));
}

fn a_refused_read_shows_no_work(runtime: &tokio::runtime::Runtime) {
    let case = home(runtime, fake_core::no_work_groups("denied", "Not a member."));
    attest(&case);
    case.pump(|case| says(case, PERSONAL_WORK_UNAVAILABLE_READ));
    assert!(!says(&case, EXPORT), "{:?}", shown(&case));
}

pub const TESTS: &[(&str, Test)] = &[
    ("your_work_waits_for_an_attested_scope", your_work_waits_for_an_attested_scope),
    (
        "attested_work_lists_every_session_and_opens_only_this_computers",
        attested_work_lists_every_session_and_opens_only_this_computers,
    ),
    ("a_refused_read_shows_no_work", a_refused_read_shows_no_work),
    ("attested_work_without_groups_says_so", attested_work_without_groups_says_so),
    ("a_failed_read_says_so_until_one_succeeds", a_failed_read_says_so_until_one_succeeds),
];
