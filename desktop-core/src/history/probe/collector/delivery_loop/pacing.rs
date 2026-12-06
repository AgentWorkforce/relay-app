//! How the delivery loop paces its passes: the pass interval, and the
//! workspace policy's periodic publish gap (`periodic_publish_seconds`) on
//! top of it.
//!
//! The client applies any locked gap it is served. Control is the only gate
//! for which workspaces get one (it serves the value only for the
//! designated internal workspace); nothing here checks the workspace.

use super::{live, pass_interval, stopping};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime};

/// How often a wait for the floor looks again, woken or not: for a stop
/// (sooner, through [`live::Shared::wait`]), for work that must not wait,
/// and for the wall clock after the computer slept.
const FLOOR_POLL: Duration = Duration::from_secs(5);

/// What one pass left, as the pacing reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PassEnd {
    /// A drain ran: the pass reached the queue (not paused, withheld or
    /// refused before it).
    pub drained: bool,
    /// The pass succeeded.
    pub ok: bool,
    /// The queue still holds work a pass can move now.
    pub backlog: bool,
    /// The pass acknowledged at least one batch.
    pub moved: bool,
    /// The queue still holds work to send, now or after a retry deadline.
    pub unsent: bool,
}

/// The earliest the next pass may start, by the monotonic clock and by the
/// wall clock, whichever passes first: a monotonic clock that stops while
/// the computer sleeps (macOS, Linux) does not stretch the gap, and one that
/// keeps counting (Windows) is not needed for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Floor {
    pub at: Instant,
    pub wall: SystemTime,
}

impl Floor {
    fn passed(&self) -> bool {
        Instant::now() >= self.at || SystemTime::now() >= self.wall
    }
}

/// The floor after a pass that started at `pass_started` (`started_wall` by
/// the wall clock) and ended as `end`, under a gap of `gap`. Only a pass
/// that drained, succeeded and left nothing to send sets one: catching up
/// (a restart, time offline, a burst, a retry after a failure) is never
/// slowed, and a pass that never reached the queue (paused or withheld)
/// does not hold back the one after it. The gap applies to whatever
/// workspace is served one: Control is the gate.
pub(super) fn publish_floor(
    pass_started: Instant,
    started_wall: SystemTime,
    end: &PassEnd,
    gap: Option<Duration>,
) -> Option<Floor> {
    let caught_up = end.drained && end.ok && !end.backlog && !end.unsent;
    gap.filter(|gap| caught_up && !gap.is_zero())
        .map(|gap| Floor {
            at: pass_started + gap,
            wall: started_wall + gap,
        })
}

/// When the next attempt is due, from `now`, for the report: the pass
/// interval, or the rest of the floor when that is later.
pub(super) fn next_due(interval: Duration, floor: Option<&Floor>, now: Instant) -> Duration {
    floor.map_or(interval, |floor| {
        interval.max(floor.at.saturating_duration_since(now))
    })
}

/// Wait until `floor` passes, whatever wakes the capture thread sends
/// meanwhile (the next pass reads everything they were for). Stops waiting
/// as soon as `stopped` holds, as promptly as [`live::Shared::wait`]
/// notices it, and when `urgent` holds: asked after each wake and at least
/// every [`FLOOR_POLL`].
pub(super) fn wait_for_floor(
    live: &live::Shared,
    floor: Option<Floor>,
    stopped: impl Fn() -> bool,
    mut urgent: impl FnMut() -> bool,
) {
    let Some(floor) = floor else {
        return;
    };
    while !floor.passed() && !stopped() {
        live.wait(floor.at.min(Instant::now() + FLOOR_POLL), &stopped);
        if urgent() {
            return;
        }
    }
}

/// One delivery pass and what follows it, as the paced loop drives them.
pub(super) trait Passes {
    /// Run one pass, started at `pass_started`.
    fn run(&mut self, pass_started: Instant) -> PassEnd;
    /// The work between passes and the pass report, with the floor the
    /// next pass waits for.
    fn settle(&mut self, pass_started: Instant, interval: Duration, floor: Option<&Floor>);
    /// The workspace policy's periodic publish gap, read afresh.
    fn gap(&self) -> Option<Duration>;
    /// Whether something waits that the floor must not hold back: a delete,
    /// a requested compaction or maintenance.
    fn urgent(&mut self) -> bool;
}

/// Run `passes` until a stop: each pass, its settling, then the wait for the
/// capture thread's wake or the pass interval, and for the floor.
pub(super) fn pace(live: &live::Shared, cancelled: &AtomicBool, passes: &mut impl Passes) {
    while !stopping(cancelled) {
        let pass_started = Instant::now();
        let started_wall = SystemTime::now();
        // Whatever the capture thread wrote before this pass, the pass reads.
        live.clear();
        let end = passes.run(pass_started);
        // A user stop is not a failed/offline cycle and must not start delivery.
        if stopping(cancelled) {
            break;
        }
        let interval = pass_interval(end.backlog, end.moved);
        let floor = publish_floor(pass_started, started_wall, &end, passes.gap());
        passes.settle(pass_started, interval, floor.as_ref());
        // The next attempt is due one interval from here, after the pass's
        // maintenance: the report names the same deadline the loop waits on.
        live.wait(Instant::now() + interval, || stopping(cancelled));
        wait_for_floor(live, floor, || stopping(cancelled), || passes.urgent());
    }
}

#[cfg(test)]
mod tests;
