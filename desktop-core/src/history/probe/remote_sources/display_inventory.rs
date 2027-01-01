//! Independent Claude display cadence; other connector cadence stays unchanged.
use super::*;
pub(super) fn claude_marker(db: &Path) -> PathBuf {
    db.with_extension("claude-display-enumerated")
}
fn read_enumeration(path: &Path) -> Enumeration {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}
pub fn last_enumeration(db: &Path) -> Enumeration {
    let mut base = read_enumeration(&marker(db));
    let overlay = read_enumeration(&claude_marker(db));
    for row in overlay.connectors {
        if row.connector == CLAUDE_WEB_CONNECTOR
            && base
                .connectors
                .iter()
                .find(|old| old.connector == row.connector)
                .is_none_or(|old| row.at_ms >= old.at_ms)
        {
            base.connectors.retain(|old| old.connector != row.connector);
            base.connectors.push(row);
        }
    }
    base
}
pub(super) fn display_due_for(host: &Host, db: &Path, at: i64) -> bool {
    let failed_recently = last_enumeration(db).connectors.into_iter().any(|row| {
        row.connector == CLAUDE_WEB_CONNECTOR
            && row.state == "failed"
            && at.saturating_sub(row.at_ms) < 300_000
    });
    !failed_recently && crate::history::claude_chat_display::refresh_due(&host.data_dir, at)
}
pub(super) fn fresh_claude(db: &Path, host: &Host) -> Option<ConnectorReport> {
    let at = now_ms();
    // A normal inventory can become due while an earlier Claude-only attempt
    // is still backed off. Preserve that report without repeating its request.
    if let Some(failed) = last_enumeration(db).connectors.into_iter().find(|row| {
        row.connector == CLAUDE_WEB_CONNECTOR
            && row.state == "failed"
            && at.saturating_sub(row.at_ms) < 300_000
    }) {
        return Some(failed);
    }
    if display_due_for(host, db, at) {
        return None;
    }
    let overlay = read_enumeration(&claude_marker(db));
    overlay.connectors.into_iter().find(|row| {
        row.connector == CLAUDE_WEB_CONNECTOR
            && row.state == "listed"
            && at.saturating_sub(row.at_ms) < 240_000
    })
}

/// Stamp the marker after a pass ran, whatever each connector did: its
/// failures are in the report and wait out the interval.
pub(super) fn mark_enumerated(db: &Path, report: &mut Enumeration) -> Result<()> {
    report.version = Some(agent_relay_node::VERSION.to_string());
    let previous = last_enumeration(db);
    let previous_marker_ms = std::fs::metadata(marker(db))
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64);
    for current in &mut report.connectors {
        if current.last_success_ms.is_some() {
            continue;
        }
        current.last_success_ms = previous
            .connectors
            .iter()
            .find(|old| old.connector == current.connector)
            .and_then(|old| {
                old.last_success_ms.or_else(|| {
                    if old.state == "listed" {
                        (old.at_ms > 0).then_some(old.at_ms).or(previous_marker_ms)
                    } else {
                        None
                    }
                })
            });
    }
    if let Some(parent) = marker(db).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(marker(db), serde_json::to_vec(report)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn report(connector: &str, at: i64) -> ConnectorReport {
        ConnectorReport {
            connector: connector.into(),
            state: "listed".into(),
            sessions: 1,
            reason: None,
            at_ms: at,
            last_success_ms: Some(at),
        }
    }
    #[test]
    fn claude_overlay_preserves_the_other_connector_and_normal_inventory_marker() {
        let temp = tempfile::tempdir().unwrap();
        let db = temp.path().join("history.db");
        let original = Enumeration {
            connectors: vec![
                report(CLAUDE_WEB_CONNECTOR, 100),
                report(CURSOR_CLOUD_CONNECTOR, 101),
            ],
            version: Some("original".into()),
        };
        crate::history::probe::save_json(&marker(&db), &original).unwrap();
        let bytes = std::fs::read(marker(&db)).unwrap();
        crate::history::probe::save_json(
            &claude_marker(&db),
            &Enumeration {
                connectors: vec![
                    report(CLAUDE_WEB_CONNECTOR, 240100),
                    report(CURSOR_CLOUD_CONNECTOR, 240101),
                ],
                version: Some("overlay".into()),
            },
        )
        .unwrap();
        let merged = last_enumeration(&db);
        assert_eq!(merged.version, original.version);
        assert_eq!(
            merged
                .connectors
                .iter()
                .find(|row| row.connector == CURSOR_CLOUD_CONNECTOR)
                .unwrap()
                .at_ms,
            101
        );
        assert_eq!(
            merged
                .connectors
                .iter()
                .find(|row| row.connector == CLAUDE_WEB_CONNECTOR)
                .unwrap()
                .at_ms,
            240100
        );
        assert_eq!(std::fs::read(marker(&db)).unwrap(), bytes);
    }
    #[test]
    fn a_failed_no_ticket_attempt_backs_off_missing_and_expired_display_receipts() {
        use crate::history::claude_chat_display::{Scope, Snapshot};
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let directory = temp.path().join("capture");
        std::fs::create_dir_all(&directory).unwrap();
        let db = directory.join("history.db");
        let host = Host {
            home: &home,
            data_dir: directory.clone(),
            keychain: claude_cloud::Keychain::new(std::sync::Arc::new(claude_cloud::NoKeychain)),
            claude: true,
        };
        let scope = Scope {
            consumer: "ab".repeat(32),
            site: "http://127.0.0.1:3100".into(),
            person: "synthetic".into(),
            workspace: "synthetic".into(),
            directory: directory.clone(),
            epoch: 1,
            incarnation: "core-a".into(),
        };
        let at = now_ms();
        crate::history::probe::save_json(
            &directory.join(format!(
                "claude-chat-display-{}.request.json",
                scope.consumer
            )),
            &serde_json::json!({"scope":scope,"expires_ms":at+90000}),
        )
        .unwrap();
        assert!(crate::history::claude_chat_display::begin(&directory, &home).is_none());
        for expired in [false, true] {
            let path = directory.join(format!(
                "claude-chat-display-{}.result.json",
                scope.consumer
            ));
            if expired {
                crate::history::probe::save_json(
                    &path,
                    &Snapshot {
                        scope: scope.clone(),
                        poll: "old".into(),
                        collector: "old".into(),
                        credential_generation: "old".into(),
                        organization: String::new(),
                        validated_ms: at - 300001,
                        sessions: BTreeSet::new(),
                    },
                )
                .unwrap();
            }
            let _ = std::fs::remove_file(claude_marker(&db));
            assert!(display_due_for(&host, &db, at));
            let mut failed = report(CLAUDE_WEB_CONNECTOR, at);
            failed.state = "failed".into();
            failed.last_success_ms = None;
            crate::history::probe::save_json(
                &claude_marker(&db),
                &Enumeration {
                    connectors: vec![failed.clone()],
                    version: None,
                },
            )
            .unwrap();
            assert!(!display_due_for(&host, &db, at + 299999));
            assert!(display_due_for(&host, &db, at + 300000));
            assert_eq!(fresh_claude(&db, &host), Some(failed));
            assert!(due(&db), "other connectors can be due independently");
            assert!(
                held_back(&db).contains(CLAUDE_WEB_CONNECTOR),
                "per-session reads keep the same Claude backoff"
            );
        }
    }
}
