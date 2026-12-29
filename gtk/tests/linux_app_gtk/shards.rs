// Pagination alone can take several minutes on either architecture. Keep
// ARM64's two existing groups; on x64 spread the rest over three displays.
pub(super) fn partition<'a>(names: &[&'a str], arm64: bool) -> Vec<Vec<&'a str>> {
    let ordinary = if arm64 { 2 } else { 3 };
    let mut groups = vec![Vec::new(); ordinary + 1];
    for (index, &name) in names.iter().enumerate() {
        let shard = if name == "sessions_paginate_on_scroll_without_controls" {
            ordinary
        } else {
            index % ordinary
        };
        groups[shard].push(name);
    }
    // Empty --exact filters would rerun the entire suite.
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect()
}
