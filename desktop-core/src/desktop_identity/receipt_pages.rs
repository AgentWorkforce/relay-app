//! Bounded requests and complete responses for scoped worker discovery.
use super::{segment, CloudError, Value};

// Keep the encoded URL below the proxy request-line limit. Every batch
// carries its own source and node constraints.
pub(super) fn receipt_paths(
    mut path: String,
    query: Option<(String, Vec<String>)>,
) -> (String, Vec<String>) {
    let mut extra = Vec::new();
    if let Some((node, ids)) = query {
        path.push_str(&format!("&spawn_node_id={}", segment(&node)));
        let base = path.clone();
        for id in ids {
            let param = format!("&spawn_invocation_id={}", segment(&id));
            if path.len() + param.len() > 4096 {
                extra.push(std::mem::replace(&mut path, base.clone()));
            }
            path.push_str(&param);
        }
    }
    (path, extra)
}

// Older servers omit receipts entirely. Mixed responses during a rollout
// cannot establish a complete snapshot, so retry without publishing it.
pub(super) fn append_receipt_page(
    snapshot: &mut Value,
    page: &mut Value,
) -> Result<(), CloudError> {
    match (
        snapshot.get_mut("spawn_receipts"),
        page.get_mut("spawn_receipts"),
    ) {
        (Some(Value::Array(rows)), Some(Value::Array(more))) => rows.append(more),
        (None, None) => (),
        _ => return Err(CloudError::Unreachable),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mixed_receipt_pages_fail_before_publishing_an_incomplete_snapshot() {
        let mut snapshot = json!({"spawn_receipts":["older"]});
        append_receipt_page(&mut snapshot, &mut json!({"spawn_receipts":["newer"]})).unwrap();
        assert_eq!(snapshot["spawn_receipts"], json!(["older", "newer"]));
        for mut incompatible in [json!({}), json!({"spawn_receipts":null})] {
            assert!(append_receipt_page(&mut snapshot, &mut incompatible).is_err());
            assert!(append_receipt_page(&mut incompatible, &mut snapshot).is_err());
        }
        assert!(append_receipt_page(&mut json!({}), &mut json!({})).is_ok());
    }

    #[test]
    fn exact_launch_queries_keep_the_node_and_every_invocation_across_batches() {
        let base = "/identities?source_id=desktop";
        assert_eq!(receipt_paths(base.into(), None), (base.into(), vec![]));
        let ids: Vec<_> = (0..200)
            .map(|i| format!("worker-{i}-{}", "a".repeat(60)))
            .collect();
        let (last, mut paths) = receipt_paths(base.into(), Some(("node-1".into(), ids.clone())));
        assert!(!paths.is_empty());
        paths.push(last);
        let mut seen = Vec::new();
        for path in &paths {
            assert!(path.len() <= 4096);
            let mut parts = path.split("&spawn_invocation_id=");
            assert_eq!(
                parts.next(),
                Some("/identities?source_id=desktop&spawn_node_id=node-1")
            );
            seen.extend(parts);
        }
        assert_eq!(seen, ids);
    }
}
