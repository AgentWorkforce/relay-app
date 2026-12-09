use super::*;
use crate::skip_panel::local::Local;
use std::collections::BTreeMap;

#[tokio::test]
async fn calling_is_unavailable_and_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let env = BTreeMap::from([
        (
            "RELAY_DESKTOP_CLAUDE".to_string(),
            dir.path().join("no-claude").display().to_string(),
        ),
        (
            "RELAY_DESKTOP_CODEX".to_string(),
            dir.path().join("no-codex").display().to_string(),
        ),
    ]);
    let local = Local::new(env, dir.path(), dir.path());
    let panel = SkipPanel::new(dir.path(), None, local);
    let state = panel.voice_state().await;
    assert!(!state.available);
    assert_eq!(state.reason.as_deref(), Some(UNAVAILABLE));
    // No provider here: no spoken turns either.
    assert_eq!(state.mode, None);
    let refused = panel
        .voice_start(&SkipVoiceStartParams {
            sdp: "v=0".into(),
            history: vec![],
        })
        .unwrap_err();
    assert_eq!(refused.data.kind, ErrorKind::Refused);
    let unknown = panel
        .voice_usage(&SkipVoiceUsageParams {
            session_id: "call-1".into(),
            seconds: 3.0,
        })
        .unwrap_err();
    assert_eq!(unknown.data.kind, ErrorKind::InvalidParams);
    // Nothing was written: no call is kept to report.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn an_older_core_s_voice_state_has_no_spoken_turns() {
    let old: SkipVoiceState =
        serde_json::from_value(serde_json::json!({"available": false, "reason": "no"})).unwrap();
    assert_eq!(old.mode, None);
    let none = serde_json::to_value(SkipVoiceState {
        available: false,
        reason: None,
        mode: None,
    })
    .unwrap();
    assert!(none.get("mode").is_none());
}
