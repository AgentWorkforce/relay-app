use super::*;
use crate::skip_panel::local::Local;
use std::collections::BTreeMap;

#[test]
fn calling_is_unavailable_and_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let local = Local::new(BTreeMap::new(), dir.path(), dir.path());
    let panel = SkipPanel::new(dir.path(), None, local);
    let state = panel.voice_state();
    assert!(!state.available);
    assert_eq!(state.reason.as_deref(), Some(UNAVAILABLE));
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
