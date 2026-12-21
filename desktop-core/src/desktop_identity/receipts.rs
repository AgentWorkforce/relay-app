//! Bound launch receipt queries to the proxy request-line budget.
use super::segment;

// Keep the encoded URL below the proxy request-line limit. Every batch
// carries its own source and node constraints.
pub(super) fn paths(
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

#[cfg(test)]
mod tests {
    use super::paths;

    #[test]
    fn exact_launch_queries_keep_the_node_and_every_invocation_across_batches() {
        let base = "/identities?source_id=desktop";
        assert_eq!(paths(base.into(), None), (base.into(), vec![]));
        let ids: Vec<_> = (0..200)
            .map(|i| format!("worker-{i}-{}", "a".repeat(60)))
            .collect();
        let (last, mut paths) = paths(base.into(), Some(("node-1".into(), ids.clone())));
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
