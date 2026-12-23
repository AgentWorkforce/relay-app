//! The header's Agents tab is still in preview: beta, alpha and development
//! builds show it, stable builds do not. macOS decides the same way for its
//! Chat and Agents tabs (`PreviewTabs`).

/// Whether a build of `version` shows the preview tabs. A stable release is
/// `major.minor.patch` with no prerelease label; everything else (a
/// `-beta.N` version, `0.0.0`, an unreadable version) is a preview build.
pub fn preview_tabs_shown(version: &str) -> bool {
    match agent_relay_desktop_core::feed::release_version(version) {
        Some((numbers, prerelease)) => prerelease.is_some() || numbers == [0; 3],
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::preview_tabs_shown;

    #[test]
    fn stable_releases_hide_the_preview_tabs() {
        assert!(!preview_tabs_shown("2026.12.21"));
        assert!(!preview_tabs_shown("2026.12.21+686"));
    }

    #[test]
    fn beta_and_alpha_builds_show_them() {
        assert!(preview_tabs_shown("2026.12.2-beta.14"));
        assert!(preview_tabs_shown("0.0.1-beta.1"));
    }

    #[test]
    fn development_builds_show_them() {
        assert!(preview_tabs_shown("0.0.0"));
        assert!(preview_tabs_shown("2026.12.21-dev+a7705a54"));
        assert!(preview_tabs_shown("development build"));
        assert!(preview_tabs_shown(""));
    }
}
