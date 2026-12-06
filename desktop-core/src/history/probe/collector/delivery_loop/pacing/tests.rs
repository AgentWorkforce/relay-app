use super::*;
use crate::workspace_policy::{parse_document, Fetched, WorkspacePolicies};
use serde_json::json;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const WORKSPACE: &str = "pacing-workspace";
const GAP: Duration = Duration::from_secs(1);

/// Caches a workspace policy locking `periodic_publish_seconds` to
/// `seconds` in `app_data`, as a read from Cloud would.
fn cache_gap(app_data: &Path, seconds: u64) {
    let policy = parse_document(&json!({ "version": 2, "revision": 2, "sections": {
        "capture": { "locked": { "periodic_publish_seconds": seconds } }
    }}))
    .unwrap();
    WorkspacePolicies::new(app_data).record(WORKSPACE, Fetched::Policy(Box::new(policy)));
}

/// Passes that end as scripted, read the gap from a cached policy like the
/// collector does, and stop the loop once the script runs out.
struct Scripted<'a> {
    ends: VecDeque<PassEnd>,
    starts: Vec<Instant>,
    settled: Vec<(Duration, Option<Floor>)>,
    app_data: &'a Path,
    cancelled: &'a AtomicBool,
    urgent: bool,
}

impl Passes for Scripted<'_> {
    fn run(&mut self, pass_started: Instant) -> PassEnd {
        self.starts.push(pass_started);
        let end = self.ends.pop_front().unwrap_or_default();
        if self.ends.is_empty() {
            self.cancelled.store(true, Ordering::Relaxed);
        }
        end
    }
    fn settle(&mut self, _: Instant, interval: Duration, floor: Option<&Floor>) {
        self.settled.push((interval, floor.copied()));
    }
    fn gap(&self) -> Option<Duration> {
        crate::workspace_policy::periodic_publish(self.app_data, WORKSPACE)
    }
    fn urgent(&mut self) -> bool {
        self.urgent
    }
}

const CAUGHT_UP: PassEnd = PassEnd {
    drained: true,
    ok: true,
    backlog: false,
    moved: true,
    unsent: false,
};

/// The gap between the first two passes of the loop, run over `first` and
/// one more pass, while the capture thread wakes the loop every 20 ms.
fn second_pass_after(first: PassEnd, gap_seconds: Option<u64>, urgent: bool) -> Duration {
    let app_data = tempfile::tempdir().unwrap();
    if let Some(seconds) = gap_seconds {
        cache_gap(app_data.path(), seconds);
    }
    let live = Arc::new(live::Shared::default());
    let cancelled = AtomicBool::new(false);
    let done = Arc::new(AtomicBool::new(false));
    let waker = {
        let (live, done) = (live.clone(), done.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(20));
                live.signal();
            }
        })
    };
    let mut passes = Scripted {
        ends: VecDeque::from([first, PassEnd::default()]),
        starts: Vec::new(),
        settled: Vec::new(),
        app_data: app_data.path(),
        cancelled: &cancelled,
        urgent,
    };
    pace(&live, &cancelled, &mut passes);
    done.store(true, Ordering::Relaxed);
    waker.join().unwrap();
    assert_eq!(passes.starts.len(), 2);
    passes.starts[1] - passes.starts[0]
}

#[test]
fn a_caught_up_pass_holds_the_next_for_the_gap_despite_wakes() {
    let waited = second_pass_after(CAUGHT_UP, Some(1), false);
    assert!(waited >= GAP, "{waited:?}");
}

#[test]
fn without_a_gap_a_wake_starts_the_next_pass_at_once() {
    for gap in [None, Some(0), Some(3_601)] {
        let waited = second_pass_after(CAUGHT_UP, gap, false);
        assert!(waited < Duration::from_millis(500), "{gap:?}: {waited:?}");
    }
}

#[test]
fn a_backlog_a_failure_or_unsent_work_sets_no_floor() {
    let moving = PassEnd {
        backlog: true,
        ..CAUGHT_UP
    };
    let stuck = PassEnd {
        backlog: true,
        moved: false,
        ..CAUGHT_UP
    };
    // A failed pass: a retry deadline makes the queue look idle.
    let failed = PassEnd {
        ok: false,
        moved: false,
        ..CAUGHT_UP
    };
    let unsent = PassEnd {
        unsent: true,
        ..CAUGHT_UP
    };
    // Paused or withheld: the pass never reached the queue.
    let undrained = PassEnd {
        drained: false,
        ..CAUGHT_UP
    };
    for end in [moving, stuck, failed, unsent, undrained] {
        let waited = second_pass_after(end, Some(1), false);
        assert!(waited < Duration::from_millis(500), "{end:?}: {waited:?}");
    }
}

#[test]
fn urgent_work_ends_the_wait_for_the_floor() {
    let waited = second_pass_after(CAUGHT_UP, Some(1), true);
    assert!(waited < Duration::from_millis(500), "{waited:?}");
}

#[test]
fn the_floor_is_reported_and_read_afresh_each_pass() {
    let app_data = tempfile::tempdir().unwrap();
    let live = live::Shared::default();
    let cancelled = AtomicBool::new(false);
    let mut passes = Scripted {
        ends: VecDeque::from([
            PassEnd {
                backlog: true,
                ..CAUGHT_UP
            },
            PassEnd::default(),
        ]),
        starts: Vec::new(),
        settled: Vec::new(),
        app_data: app_data.path(),
        cancelled: &cancelled,
        urgent: false,
    };
    cache_gap(app_data.path(), 2);
    pace(&live, &cancelled, &mut passes);
    // A moving backlog: no gap between passes and no floor.
    assert_eq!(passes.settled, [(Duration::ZERO, None)]);
    assert_eq!(passes.gap(), Some(Duration::from_secs(2)));
    cache_gap(app_data.path(), 120);
    assert_eq!(passes.gap(), Some(Duration::from_secs(120)));
}

#[test]
fn a_stop_ends_the_wait_for_the_floor_promptly() {
    let live = live::Shared::default();
    let stop = AtomicBool::new(false);
    let started = Instant::now();
    let floor = publish_floor(
        started,
        SystemTime::now(),
        &CAUGHT_UP,
        Some(Duration::from_secs(3_600)),
    );
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            stop.store(true, Ordering::Relaxed);
        });
        wait_for_floor(&live, floor, || stop.load(Ordering::Relaxed), || false);
    });
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn the_wall_clock_ends_the_floor_after_a_sleep() {
    let live = live::Shared::default();
    // The monotonic clock stood still while the computer slept; the wall
    // clock says the gap is over.
    let floor = Floor {
        at: Instant::now() + Duration::from_secs(3),
        wall: SystemTime::now() - Duration::from_secs(1),
    };
    let before = Instant::now();
    wait_for_floor(&live, Some(floor), || false, || false);
    assert!(before.elapsed() < Duration::from_millis(100));
    let before = Instant::now();
    // Either clock ends it: a wall clock set back does not stretch it.
    let floor = Floor {
        at: Instant::now() + Duration::from_millis(200),
        wall: SystemTime::now() + Duration::from_secs(3_600),
    };
    wait_for_floor(&live, Some(floor), || false, || false);
    assert!(before.elapsed() < Duration::from_secs(2));
}

#[test]
fn the_report_names_the_later_of_the_interval_and_the_floor() {
    let now = Instant::now();
    let interval = Duration::from_secs(20);
    assert_eq!(next_due(interval, None, now), interval);
    let floor = |rest: Duration| Floor {
        at: now + rest,
        wall: SystemTime::now() + rest,
    };
    assert_eq!(
        next_due(interval, Some(&floor(Duration::from_secs(60))), now),
        Duration::from_secs(60)
    );
    assert_eq!(
        next_due(interval, Some(&floor(Duration::from_secs(5))), now),
        interval
    );
    // A floor already passed leaves the interval.
    assert_eq!(
        next_due(Duration::ZERO, Some(&floor(Duration::ZERO)), now),
        Duration::ZERO
    );
}

#[test]
fn only_a_drained_successful_caught_up_pass_sets_a_floor() {
    let started = Instant::now();
    let wall = SystemTime::now();
    assert_eq!(
        publish_floor(started, wall, &CAUGHT_UP, Some(GAP)),
        Some(Floor {
            at: started + GAP,
            wall: wall + GAP
        })
    );
    assert_eq!(publish_floor(started, wall, &CAUGHT_UP, None), None);
    assert_eq!(
        publish_floor(started, wall, &CAUGHT_UP, Some(Duration::ZERO)),
        None
    );
}
