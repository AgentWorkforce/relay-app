//! The periodic publish gap the collector reads from the cache.

use super::*;
use std::time::Duration;

/// A v2 document locking `periodic_publish_seconds` to `seconds`, or
/// leaving it out.
fn gap(revision: i64, seconds: Option<Value>) -> Value {
    let mut document = example(revision);
    if let Some(seconds) = seconds {
        document["sections"]["capture"]["locked"]["periodic_publish_seconds"] = seconds;
    }
    document
}

#[tokio::test]
async fn the_collector_reads_the_locked_gap_from_the_v2_cache() {
    let (dir, policy) = policies();
    let read = || periodic_publish(dir.path(), WORKSPACE);
    // Nothing cached, and signed out: off.
    assert_eq!(read(), None);
    assert_eq!(periodic_publish(dir.path(), ""), None);
    let cloud = FakeCloud::answering(vec![
        me(Some(gap(2, Some(json!(60))))),
        me(Some(gap(3, Some(json!(3_600))))),
        me(Some(gap(4, Some(json!(0))))),
        me(Some(gap(5, Some(json!(3_601))))),
        me(Some(gap(6, Some(json!(1))))),
        me(Some(gap(7, None))),
        me(Some(gap(8, Some(json!(90))))),
        me(None),
    ]);
    // Served only in v2 `capture.locked`; the v1 policy (`capture_v1`) has
    // no such setting and still applies on its own.
    policy.refresh(&cloud, WORKSPACE).await;
    assert_eq!(read(), Some(Duration::from_secs(60)));
    assert_eq!(
        policy.enforced_sharing(Some(WORKSPACE)),
        Some(crate::contract::account::SharingMode::All)
    );
    assert!(!policy
        .enforced_settings(Some(WORKSPACE))
        .contains_key("periodic_publish_seconds"));
    assert_eq!(policy.oops_window_ms(Some(WORKSPACE)), None);
    // Each read changes what the next pass reads.
    policy.refresh(&cloud, WORKSPACE).await;
    assert_eq!(read(), Some(Duration::from_secs(3_600)));
    // Zero and out of range are dropped from the document: off.
    for _ in 0..2 {
        policy.refresh(&cloud, WORKSPACE).await;
        assert_eq!(read(), None);
        assert!(!policy
            .workspace_policy(WORKSPACE)
            .is_locked(Key::PeriodicPublishSeconds));
    }
    policy.refresh(&cloud, WORKSPACE).await;
    assert_eq!(read(), Some(Duration::from_secs(1)));
    // Absent is off.
    policy.refresh(&cloud, WORKSPACE).await;
    assert_eq!(read(), None);
    policy.refresh(&cloud, WORKSPACE).await;
    assert_eq!(read(), Some(Duration::from_secs(90)));
    // A read without the document lifts it.
    policy.refresh(&cloud, WORKSPACE).await;
    assert_eq!(read(), None);
    // Another workspace is not paced.
    assert_eq!(periodic_publish(dir.path(), "another"), None);
    // An unreadable cache is off.
    std::fs::write(dir.path().join(FILE), b"not json").unwrap();
    assert_eq!(read(), None);
}

#[test]
fn only_the_locked_tier_and_whole_seconds_in_range_count() {
    for (seconds, expected) in [
        (json!(1), Some(1)),
        (json!(3_600), Some(3_600)),
        (json!(0), None),
        (json!(3_601), None),
        (json!(-1), None),
        (json!(1.5), None),
        (json!("60"), None),
        (json!(null), None),
    ] {
        let policy = parsed(gap(2, Some(seconds.clone())));
        assert_eq!(
            periodic_publish_of(&policy),
            expected.map(Duration::from_secs),
            "{seconds}"
        );
    }
    // A default tier is not allowed for a capture key and never applies.
    let mut document = example(2);
    document["sections"]["capture"]["defaults"]["periodic_publish_seconds"] = json!(60);
    assert_eq!(periodic_publish_of(&parsed(document)), None);
}
