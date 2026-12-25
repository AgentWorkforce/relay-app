//! The Mac's `SkipEvidenceTests` pins the same behaviour.
use super::*;
use crate::models::WorkGroup;

fn reference(handle: &str, key: &str, title: &str) -> SkipEvidenceReference {
    SkipEvidenceReference {
        handle: handle.into(),
        key: key.into(),
        title: title.into(),
    }
}

#[test]
fn citations_become_links_that_name_their_session() {
    let references = BTreeMap::from([
        (
            "S1".to_string(),
            reference("S1", "codex:one", "Fix [login]"),
        ),
        ("S2".to_string(), reference("S2", "claude:two", "Docs")),
    ]);
    let linked = skip_citations_linked(
        "Done: [S1, S2]. Unknown [S9]. Code `[S1]`. Link [x](https://a.b) [note]",
        &references,
    );
    assert_eq!(
        linked,
        "Done: [Fix (login)](agentrelay-skip://session?key=codex%3Aone), [Docs](agentrelay-skip://session?key=claude%3Atwo). Unknown [S9]. Code `[S1]`. Link [x](https://a.b) [note]"
    );
    assert_eq!(
        skip_citation_key(&skip_citation_uri("codex:one")).as_deref(),
        Some("codex:one")
    );
    // The Mac's link form opens the same session.
    assert_eq!(
        skip_citation_key("agentrelay-skip://session?key=codex:one").as_deref(),
        Some("codex:one")
    );
    assert_eq!(skip_citation_key("https://session?key=codex:one"), None);
    assert_eq!(skip_citations_linked("[S1]", &BTreeMap::new()), "[S1]");
}

#[test]
fn the_period_is_today_unless_a_time_scope_says_otherwise() {
    let now = Local.with_ymd_and_hms(2026, 12, 24, 15, 30, 0).unwrap();
    let scope = |title: &str| OrchestratorScope {
        kind: "Time".into(),
        title: title.into(),
        reference: format!("[Time: {title}]"),
    };
    let at = |y, m, d| {
        Local
            .with_ymd_and_hms(y, m, d, 0, 0, 0)
            .unwrap()
            .timestamp_millis()
    };
    assert_eq!(
        skip_evidence_period(&[], now),
        ("Today".into(), at(2026, 12, 24))
    );
    assert_eq!(
        skip_evidence_period(&[scope("This week")], now),
        ("This week".into(), at(2026, 12, 21))
    );
    assert_eq!(
        skip_evidence_period(&[scope("This month")], now),
        ("This month".into(), at(2026, 12, 1))
    );
}

#[test]
fn hidden_sessions_and_scopes_shape_the_request() {
    let group: WorkGroup = serde_json::from_value(serde_json::json!({
        "id": "g1", "kind": "task", "summary": "Login work", "state": "open", "memberCount": 1,
        "members": [{"session": {"source": "codex", "sessionId": "one"}}],
        "edges": [], "pullRequests": [{"repository": "acme/app", "number": 7}], "decisions": []
    }))
    .unwrap();
    let topic = WorkGroupTopic::new(&group);
    let task_scope = OrchestratorScope {
        kind: "Task".into(),
        title: "Login".into(),
        reference: "work-group:g1".into(),
    };
    let session_scope = OrchestratorScope {
        kind: "Session".into(),
        title: "Docs".into(),
        reference: "[Session: Docs; source: claude; id: two]".into(),
    };
    let captured = HashMap::from([(
        session_scope.reference.clone(),
        BTreeSet::from(["claude:two".to_string()]),
    )]);
    let hidden = HashSet::from(["codex:secret".to_string()]);
    let titles = vec![
        ("codex:one".to_string(), "Fix login".to_string()),
        ("codex:secret".to_string(), "Hidden work".to_string()),
    ];
    let references =
        BTreeMap::from([("S1".to_string(), reference("S1", "codex:one", "Fix login"))]);
    let params = skip_evidence_params(
        &[task_scope, session_scope],
        &captured,
        &hidden,
        &titles,
        std::slice::from_ref(&topic),
        &references,
        Local::now(),
    );
    assert_eq!(params.period, "Today");
    assert_eq!(params.hidden, ["codex:secret"]);
    assert_eq!(
        params.keys,
        Some(vec!["claude:two".to_string(), "codex:one".to_string()])
    );
    assert_eq!(
        params
            .titles
            .iter()
            .map(|r| r.key.as_str())
            .collect::<Vec<_>>(),
        ["codex:one"]
    );
    assert_eq!(
        params.handles,
        vec![reference("S1", "codex:one", "Fix login")]
    );
    assert_eq!(params.tasks.len(), 1);
    assert_eq!(params.tasks[0].state.as_deref(), Some("open"));
    assert!(params.tasks[0].summary.ends_with("PRs: acme/app#7."));
    assert_eq!(params.tasks[0].keys, ["codex:one"]);
    assert_eq!(
        skip_fallback_answer("Codex couldn't answer (Sign in to Codex.)", "- [S1] (not running): Merged."),
        "Codex couldn't answer (Sign in to Codex.), so here is what the session evidence shows.\n\n- [S1] (not running): Merged."
    );
}

#[test]
fn a_person_or_agent_chip_narrows_to_its_own_sessions() {
    for kind in ["Person", "Agent"] {
        let scope = OrchestratorScope {
            kind: kind.into(),
            title: "Reviewer".into(),
            reference: format!("[{kind}: @reviewer]"),
        };
        let captured = HashMap::from([(
            scope.reference.clone(),
            BTreeSet::from(["codex:two".to_string(), "codex:one".to_string()]),
        )]);
        assert_eq!(
            skip_evidence_keys(std::slice::from_ref(&scope), &captured, &[]),
            Some(vec!["codex:one".to_string(), "codex:two".to_string()])
        );
    }
    let time = OrchestratorScope {
        kind: "Time".into(),
        title: "This week".into(),
        reference: "[Time: This week]".into(),
    };
    assert_eq!(skip_evidence_keys(&[time], &HashMap::new(), &[]), None);
}
