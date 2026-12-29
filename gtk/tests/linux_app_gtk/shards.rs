// Keep two GTK processes on both architectures. Three concurrent displays
// can starve the GTK event loop on hosted x64 runners.
pub(super) fn partition<'a>(names: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut groups = [Vec::new(), Vec::new()];
    for (index, &name) in names.iter().enumerate() {
        groups[index % 2].push(name);
    }
    // Empty --exact filters would rerun the entire suite.
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect()
}
