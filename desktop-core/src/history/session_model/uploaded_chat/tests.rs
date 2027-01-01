use super::*;
use serde_json::json;

fn row() -> LocalSessionRow {
    serde_json::from_value(json!({"upload": {
        "source":"claude", "session_id":"cse_01V4fkYC9njxRNbCrYoDVVpy", "title":"Chat",
        "is_agent":false, "included":true, "originator":"claude-desktop", "status":"uploaded"
    }, "relay":null}))
    .unwrap()
}

fn entry(id: &str) -> LocalTranscriptEntry {
    LocalTranscriptEntry {
        id: id.into(),
        role: "user".into(),
        kind: "text".into(),
        text: id.into(),
        image_path: None,
        timestamp_ms: 0,
        truncated: false,
    }
}

fn page(ids: &[&str], next: Option<&str>) -> CloudTranscriptPage {
    CloudTranscriptPage {
        entries: ids.iter().map(|id| entry(id)).collect(),
        next_cursor: next.map(str::to_owned),
    }
}

#[test]
fn only_explicitly_uploaded_desktop_chat_is_eligible() {
    let base = row();
    assert!(uploaded_chat_id(&base).is_some());
    for (field, value) in [
        ("included", json!(false)),
        ("status", json!("queued")),
        ("status", json!("not_shared")),
        ("originator", json!("cli")),
        ("originator", json!(null)),
        ("source", json!("codex")),
        ("session_id", json!("cse_short")),
        ("session_id", json!("cse_aaaaaaaaaaaaaaaa/path")),
    ] {
        let mut encoded = serde_json::to_value(&base).unwrap();
        encoded["upload"][field] = value;
        let changed = serde_json::from_value(encoded).unwrap();
        assert!(uploaded_chat_id(&changed).is_none(), "{field}");
    }
    let mut absent = base;
    absent.upload = None;
    assert!(uploaded_chat_id(&absent).is_none());
}

#[test]
fn opaque_backwards_pages_prepend_in_chronological_order_and_dedupe() {
    let mut pages = UploadedChatPages::default();
    pages
        .append(page(&["d", "c"], Some("opaque:older")))
        .unwrap();
    assert_eq!(pages.cursor.as_deref(), Some("opaque:older"));
    assert!(!pages.complete);
    pages.append(page(&["c", "b", "a"], None)).unwrap();
    assert_eq!(
        pages
            .entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c", "d"]
    );
    assert!(pages.complete);
}

#[test]
fn repeated_cursor_and_conflicting_entry_stop_with_partial_copy_preserved() {
    let mut pages = UploadedChatPages::default();
    pages.append(page(&["b"], Some("older"))).unwrap();
    assert!(pages.append(page(&["a"], Some("older"))).is_err());
    assert_eq!(pages.entries, vec![entry("b")]);
    let mut conflict = entry("b");
    conflict.text = "changed".into();
    assert!(pages
        .append(CloudTranscriptPage {
            entries: vec![conflict],
            next_cursor: None
        })
        .is_err());
    assert_eq!(pages.entries, vec![entry("b")]);
    assert!(!pages.complete);
}

#[test]
fn empty_terminal_page_is_complete_but_page_limit_is_not() {
    let mut empty = UploadedChatPages::default();
    empty.append(page(&[], None)).unwrap();
    assert!(empty.complete);
    let mut bounded = UploadedChatPages::default();
    for n in 0..200 {
        bounded
            .append(page(&[], Some(&format!("page-{n}"))))
            .unwrap();
    }
    assert!(bounded.append(page(&[], None)).is_err());
    assert!(!bounded.complete);
}
