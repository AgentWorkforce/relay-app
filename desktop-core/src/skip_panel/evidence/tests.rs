use super::*;
use crate::contract::skip_panel::{SkipEvidenceParams, SkipEvidenceReference, SkipEvidenceTask};
use std::time::Instant;

const DAY: i64 = 86_400_000;
const NOW: i64 = 1_798_000_000_000;

fn params() -> SkipEvidenceParams {
    SkipEvidenceParams {
        since_ms: NOW - DAY,
        until_ms: None,
        period: "Today".into(),
        keys: None,
        hidden: vec![],
        handles: vec![],
        tasks: vec![],
        titles: vec![],
    }
}

fn digest(n: usize, outcome: Option<&str>) -> Digest {
    Digest {
        key: format!("codex:s{n}"),
        source: "codex".into(),
        title: format!("Session {n}"),
        project: Some("relay-app".into()),
        branch: Some(format!("b{}", n % 3)),
        first_ms: Some(NOW - 3_600_000),
        last_ms: Some(NOW - n as i64 * 1_000),
        asked: Some(format!("Please do task {n}")),
        outcome: outcome.map(str::to_owned),
        ..Digest::default()
    }
}

fn digests(count: usize, outcome: &str) -> Vec<Digest> {
    (0..count).map(|n| digest(n, Some(outcome))).collect()
}

#[test]
fn outcomes_are_sent_with_handles_newest_first() {
    let ev = evidence(
        &params(),
        vec![
            digest(0, Some("Merged the login fix; CI green.")),
            digest(1, None),
        ],
        &HashSet::from(["codex:s1".to_string()]),
        Instant::now(),
    );
    assert!(ev.text.contains("[S1] Session 0"));
    assert!(ev.text.contains("Outcome: Merged the login fix; CI green."));
    assert!(ev.text.contains("[S2] Session 1"));
    assert!(ev.text.contains("Outcome: none recorded yet."));
    assert!(ev.text.contains("running now"));
    assert!(ev.text.find("[S1]").unwrap() < ev.text.find("[S2]").unwrap());
    assert_eq!((ev.matched, ev.detailed, ev.listed), (2, 2, 0));
    assert_eq!(ev.references.len(), 2);
    assert_eq!(ev.references[0].key, "codex:s0");
    assert!(!ev.text.contains("[id:"));
    assert!(ev
        .fallback
        .contains("- [S1] (not running): Merged the login fix"));
    assert!(ev
        .fallback
        .contains("- [S2] (running): No outcome recorded yet."));
}

#[test]
fn outcome_excerpts_are_capped_per_session_and_in_total() {
    let long = "word ".repeat(2_000);
    let ev = evidence(
        &params(),
        digests(400, &long),
        &HashSet::new(),
        Instant::now(),
    );
    assert!(ev.text.chars().count() <= TEXT_CHARS);
    assert!(ev.detailed as usize <= DETAILED);
    for line in ev.text.lines().filter(|l| l.starts_with("  Outcome: ")) {
        assert!(line.chars().count() <= OUTCOME_CHARS + 12, "{}", line.len());
    }
    assert_eq!(ev.matched, 400);
    assert!(ev.listed > 0, "the rest get one line each");
    let shown = (ev.detailed + ev.listed) as usize;
    assert!(shown < 400);
    assert!(ev
        .text
        .contains(&format!("…and {} more sessions not shown.", 400 - shown)));
    assert_eq!(
        ev.references.len(),
        shown,
        "no handle for an unshown session"
    );
}

#[test]
fn every_matching_session_is_listed_when_they_fit() {
    let ev = evidence(
        &params(),
        digests(60, "Done."),
        &HashSet::new(),
        Instant::now(),
    );
    assert_eq!((ev.detailed + ev.listed) as usize, 60);
    assert!(ev.text.contains("Also active (one line each):"));
    assert!(!ev.text.contains("more sessions not shown"));
}

#[test]
fn hidden_and_out_of_scope_sessions_are_left_out() {
    let mut p = params();
    p.hidden = vec!["codex:s1".into()];
    p.keys = Some(vec!["codex:s1".into(), "codex:s2".into()]);
    let mut list = digests(4, "Done.");
    list[1].outcome = Some("SECRET hidden outcome".into());
    let ev = evidence(&p, list, &HashSet::new(), Instant::now());
    assert!(!ev.text.contains("SECRET"));
    assert!(!ev.fallback.contains("SECRET"));
    assert!(!ev.text.contains("Session 1"));
    assert!(ev.text.contains("Session 2"));
    assert!(!ev.text.contains("Session 0") && !ev.text.contains("Session 3"));
    assert_eq!(ev.matched, 1);
    assert!(ev.references.iter().all(|r| r.key != "codex:s1"));
}

#[test]
fn earlier_handles_are_kept_and_new_ones_count_on() {
    let mut p = params();
    p.handles = vec![
        SkipEvidenceReference {
            handle: "S4".into(),
            key: "codex:s2".into(),
            title: "x".into(),
        },
        SkipEvidenceReference {
            handle: "S7".into(),
            key: "codex:gone".into(),
            title: "y".into(),
        },
    ];
    let ev = evidence(&p, digests(3, "Done."), &HashSet::new(), Instant::now());
    assert!(ev.text.contains("[S4] Session 2"));
    assert!(ev.text.contains("[S8] Session 0"));
    assert!(ev.text.contains("[S9] Session 1"));
}

#[test]
fn overlaps_tasks_and_titles_are_described() {
    let mut p = params();
    p.titles = vec![SkipEvidenceReference {
        handle: String::new(),
        key: "codex:s0".into(),
        title: "Renamed".into(),
    }];
    p.tasks = vec![SkipEvidenceTask {
        title: "Ship login".into(),
        summary: "PR open".into(),
        state: Some("waiting".into()),
        keys: vec!["codex:s0".into(), "codex:unknown".into()],
    }];
    let ev = evidence(&p, digests(4, "Done."), &HashSet::new(), Instant::now());
    assert!(ev.text.contains("[S1] Renamed"));
    assert!(ev.text.contains("- relay-app @ b0: [S1], [S4]"));
    assert!(ev
        .text
        .contains("- Ship login (waiting): PR open Sessions: [S1]"));
}

#[test]
fn an_empty_period_says_so() {
    let ev = evidence(&params(), vec![], &HashSet::new(), Instant::now());
    assert!(ev
        .text
        .contains("No sessions with recorded activity were found for today."));
    assert_eq!(ev.fallback, "No sessions with recorded activity were found for today.");
    assert!(ev.references.is_empty());
}

/// A codex rollout whose last activity is `at`, ending with `answer`.
fn rollout(root: &std::path::Path, id: &str, at: &str, answer: &str) {
    let lines = [
        serde_json::json!({"type":"session_meta","timestamp":at,"payload":{"id":id,"cwd":"/work/relay"}}),
        serde_json::json!({"type":"event_msg","timestamp":at,"payload":{"type":"user_message","message":format!("Please fix {id}")}}),
        serde_json::json!({"type":"event_msg","timestamp":at,"payload":{"type":"agent_message","message":answer}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let path = root.join(format!("rollout-{id}.jsonl"));
    std::fs::write(&path, text).unwrap();
    // Discovery dates a session by its file, as a provider's writes do.
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms(at) as u64);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

fn store(home: &std::path::Path) -> std::path::PathBuf {
    let path = home.join("install/history.db");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut options = ai_hist::StoreOptions::default();
    options.db_path = Some(path.clone());
    options.roots = Some(ai_hist::ProviderRoots::from_home(
        home.to_owned(),
        home.join("opencode.db"),
    ));
    let store = ai_hist::SessionStore::open(options).unwrap();
    let mut discovery = ai_hist::DiscoveryOptions::default();
    discovery.sources = Some(vec![ai_hist::Source::Codex]);
    discovery.skip_protected_folder_identity = true;
    store.discover(discovery).unwrap();
    // The history collector ingests sessions in the background; the
    // catalog's last assistant text comes from that.
    let ids: Vec<_> = store
        .sessions(ai_hist::CatalogQuery::default())
        .map(|row| row.unwrap().session_id)
        .collect();
    for id in ids {
        store
            .hydrate(
                &ai_hist::SessionRef::id(ai_hist::Source::Codex, id),
                ai_hist::HydrateOptions::default(),
            )
            .unwrap();
    }
    path
}

fn ms(at: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(at)
        .unwrap()
        .timestamp_millis()
}

#[test]
fn the_index_gives_the_period_newest_first_without_reset_sessions() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(".codex/sessions");
    std::fs::create_dir_all(&root).unwrap();
    rollout(&root, "rw_old", "2026-12-20T10:00:00Z", "Old work.");
    rollout(
        &root,
        "rw_a",
        "2026-12-22T09:00:00Z",
        "Fixed the redirect; tests pass.",
    );
    rollout(
        &root,
        "rw_b",
        "2026-12-22T11:00:00Z",
        "Opened PR 12; CI failing on lint.",
    );
    rollout(&root, "rw_reset", "2026-12-22T12:00:00Z", "Reset away.");
    std::fs::create_dir_all(home.path().join(".agentworkforce")).unwrap();
    std::fs::write(
        home.path()
            .join(".agentworkforce/session-reset-baseline.json"),
        serde_json::json!([{"source":"codex","session_id":"rw_reset"}]).to_string(),
    )
    .unwrap();
    let path = store(home.path());
    let found = read_index(&path, home.path(), ms("2026-12-22T00:00:00Z"), None).unwrap();
    let keys: Vec<_> = found.iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys, ["codex:rw_b", "codex:rw_a"]);
    assert_eq!(
        found[0].outcome.as_deref(),
        Some("Opened PR 12; CI failing on lint.")
    );
    assert_eq!(found[1].asked.as_deref(), Some("Please fix rw_a"));
    assert_eq!(found[0].project.as_deref(), Some("relay"));
    let until = read_index(
        &path,
        home.path(),
        ms("2026-12-22T00:00:00Z"),
        Some(ms("2026-12-22T10:00:00Z")),
    )
    .unwrap();
    assert_eq!(
        until.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
        ["codex:rw_a"]
    );
}

/// Times a "today" question over a large history: `cargo test -p
/// agent-relay-desktop-core evidence_build_time -- --ignored --nocapture`.
/// `SKIP_EVIDENCE_DB` names an existing history.db to time instead.
#[test]
#[ignore]
fn evidence_build_time() {
    let home = tempfile::tempdir().unwrap();
    let path = match std::env::var("SKIP_EVIDENCE_DB") {
        Ok(path) => std::path::PathBuf::from(path),
        Err(_) => {
            let root = home.path().join(".codex/sessions");
            std::fs::create_dir_all(&root).unwrap();
            let now = chrono::Utc::now();
            for n in 0..5_000 {
                let at = (now - chrono::Duration::minutes(n * 7)).to_rfc3339();
                rollout(
                    &root,
                    &format!("rw_{n:05}"),
                    &at,
                    &"Did the thing. ".repeat(40),
                );
            }
            let started = Instant::now();
            let path = store(home.path());
            println!("indexed 5000 sessions in {:?}", started.elapsed());
            path
        }
    };
    use chrono::{Local, TimeZone};
    let today = Local::now().date_naive().and_hms_opt(0, 0, 0).unwrap();
    let since = Local
        .from_local_datetime(&today)
        .single()
        .unwrap()
        .timestamp_millis();
    for (label, since) in [
        ("Today", since),
        ("This week", since - 6 * DAY),
        ("This month", since - 29 * DAY),
    ] {
        let started = Instant::now();
        let digests = read_index(&path, home.path(), since, None).unwrap();
        let read = started.elapsed();
        let mut p = params();
        p.since_ms = since;
        p.period = label.into();
        let ev = evidence(&p, digests, &HashSet::new(), started);
        println!(
            "{label}: {} matched, {} detailed, {} listed, {} chars; index read {:?}, total {} ms",
            ev.matched,
            ev.detailed,
            ev.listed,
            ev.text.chars().count(),
            read,
            ev.build_ms
        );
    }
}
