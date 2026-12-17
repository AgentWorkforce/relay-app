//! The uploader's safety-net read on the app's poll.
use super::app::App;

/// Poll ticks between reads of the uploader without an event: 60 s of the
/// app's 5 s poll.
pub(super) const SAFETY_NET_TICKS: u32 = 12;

/// The poll's next tick: it counts a minute of polls, then starts again.
pub(super) fn next_tick(tick: u32) -> u32 {
    (tick + 1) % SAFETY_NET_TICKS
}

/// Whether the safety net reads the sessions as well as the status: whenever
/// the window is visible, whatever page it shows, as on the Mac, so a session
/// row's upload status never goes stale off the Sessions page.
pub(super) fn reads_sessions(visible: bool) -> bool {
    visible
}

impl App {
    /// The uploader's status and sessions arrive as `invalidated` events;
    /// the poll reads them again every 60 s only as a safety net, sessions
    /// too while the window is visible.
    pub(super) fn uploader_safety_net(&self, ticks: u32, visible: bool) {
        if ticks % SAFETY_NET_TICKS == 0 {
            self.refresh_uploader(reads_sessions(visible));
        }
    }
}

#[cfg(test)]
mod safety_net_tests {
    /// Uploader status and sessions arrive as `invalidated` events; the
    /// poll is a minute-long safety net, as on the Mac.
    #[test]
    fn the_uploader_poll_is_a_minute_long_safety_net() {
        assert_eq!(
            super::super::app::POLL_INTERVAL * super::SAFETY_NET_TICKS,
            std::time::Duration::from_secs(60)
        );
    }

    /// A session row's upload status is derived from the sessions, so the
    /// poll reads them on every page while the window is visible.
    #[test]
    fn the_safety_net_reads_sessions_whenever_the_window_is_visible() {
        assert!(super::reads_sessions(true));
        assert!(!super::reads_sessions(false));
    }
}
