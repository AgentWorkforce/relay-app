// On Linux ARM64 the pagination case takes several minutes by itself.
// Start it alongside both ordinary shards, keeping every other case in
// its original process and order. Never pass an empty --exact filter.
pub(super) fn partition<'a>(names: &[&'a str], arm64: bool) -> Vec<Vec<&'a str>> {
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for (index, &name) in names.iter().enumerate() {
        let shard = if arm64 && name == "sessions_paginate_on_scroll_without_controls" {
            2
        } else {
            index % 2
        };
        groups[shard].push(name);
    }
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect()
}
