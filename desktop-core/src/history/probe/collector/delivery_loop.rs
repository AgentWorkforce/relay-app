use super::{super::live, *};
mod maintenance;
use maintenance::Maintenance;

/// The delivery loop: one bounded pass at a time, woken early by the capture
/// thread when local history gained something to deliver. A pass that moved
/// a backlog is followed at once; otherwise the next waits for the capture
/// thread's wake or the pass interval, whichever comes first. Under the
/// workspace policy's periodic publish gap, a pass that follows a caught-up
/// one also waits until that gap has passed since the caught-up pass
/// started, wakes or not; see [`publish_floor`].
pub(super) fn deliver_until_stopped(
    directory: &Path,
    startup_id: &str,
    config: &Config,
    cancelled: &Arc<AtomicBool>,
    live: &live::Shared,
) {
    let maintenance = Maintenance::default();
    let shutdown = AtomicBool::new(false);
    std::thread::scope(|scope| {
        if delivery::live_lane::enabled() {
            scope.spawn(|| {
                deliver_live_until_stopped(directory, config, cancelled, &maintenance, &shutdown)
            });
        }
        struct StopOnDrop<'a>(&'a AtomicBool);
        impl Drop for StopOnDrop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _shutdown = StopOnDrop(&shutdown);
        deliver_history_until_stopped(directory, startup_id, config, cancelled, live, &maintenance);
    });
}

fn deliver_live_until_stopped(
    directory: &Path,
    config: &Config,
    cancelled: &AtomicBool,
    maintenance: &Maintenance,
    shutdown: &AtomicBool,
) {
    let mut session: Option<worker::DrainSession> = None;
    let mut retried: Option<String> = None;
    let mut last_error: Option<Instant> = None;
    while !stopping(cancelled) && !shutdown.load(Ordering::Relaxed) {
        let attempt = (|| -> Result<()> {
            let Some(_permit) = maintenance.read() else {
                return Ok(());
            };
            if session.is_none() {
                session = Some(worker::DrainSession::open(&directory.join("history.db"))?);
            }
            let session = session.as_mut().context("live delivery unavailable")?;
            let Some(id) =
                delivery::live_lane::ensure(session.connection()?, &config.job_id, now())?
            else {
                return Ok(());
            };
            if retried.as_deref() != Some(&id) {
                delivery::retry_job_for_build(
                    session.connection()?,
                    &id,
                    agent_relay_node::VERSION,
                    None,
                )?;
                retried = Some(id.clone());
            }
            let Some(window) = passes::pass_window(config) else {
                return Ok(());
            };
            let mut child = config.clone();
            child.job_id = id;
            // Reuse the production receiver, identity, scrub and dispatch path.
            passes::deliver(session, &child, cancelled, window)?;
            Ok(())
        })();
        if attempt.is_ok() {
            last_error = None;
        } else if !stopping(cancelled)
            && last_error.is_none_or(|last| last.elapsed() >= Duration::from_secs(60))
        {
            eprintln!("live upload pass deferred; durable queue retained");
            last_error = Some(Instant::now());
        }
        for _ in 0..5 {
            if stopping(cancelled) || shutdown.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn deliver_history_until_stopped(
    directory: &Path,
    startup_id: &str,
    config: &Config,
    cancelled: &Arc<AtomicBool>,
    live: &live::Shared,
    maintenance: &Maintenance,
) {
    let mut session: Option<worker::DrainSession> = None;
    let mut performance = performance::Window::start();
    let mut deferral: Option<BusyDeferral> = None;
    while !stopping(cancelled) {
        let pass_started = Instant::now();
        // Whatever the capture thread wrote before this pass, the pass reads.
        live.clear();
        let delivery = (|| {
            let Some(_permit) = maintenance.read() else {
                return Ok(());
            };
            if session.is_none() {
                session = Some(worker::DrainSession::open(&directory.join("history.db"))?);
            }
            deliver_captured_on(
                directory,
                config,
                false,
                cancelled,
                session.as_mut().context("delivery session unavailable")?,
            )
        })();
        let delivery_elapsed = pass_started.elapsed();
        // A user stop is not a failed/offline cycle and must not start delivery.
        if stopping(cancelled) {
            break;
        }
        let metrics = PassMetrics::take();
        // The pass's last drain already read the queue it left; only a pass
        // that ran none reads it again.
        let backlog = metrics
            .as_ref()
            .map_or_else(|| backlog_pending(directory, config), |m| m.backlog);
        let moved = delivery.is_ok()
            && metrics
                .as_ref()
                .is_some_and(|metrics| metrics.drain.batches_acknowledged > 0);
        let interval = pass_interval(backlog, moved);
        let floor = publish_floor(pass_started, backlog, passes::periodic_publish(config));
        // Between passes, never beside one: the rewrite holds the store's
        // write lock for its whole length. Retention then publishes how far
        // uploads were acknowledged and evicts expired history no upload
        // still needs.
        let compaction = if live.take_compact_due() || maintenance.requested() {
            maintenance.request();
            if let Some(_permit) = maintenance.write() {
                let started = Instant::now();
                live::compact_store(directory, &directory.join("history.db"));
                maintenance.completed();
                Some(started.elapsed())
            } else {
                live.defer_compact();
                None
            }
        } else {
            None
        };
        let retention_started = Instant::now();
        crate::history::retention::maintain(directory, cancelled);
        let retention_elapsed = retention_started.elapsed();
        // The session census follows what this pass captured, so status
        // counts sessions without walking every identity the store holds.
        let census_started = Instant::now();
        let census = session.as_mut().map(|session| {
            session
                .connection()
                .and_then(delivery::refresh_session_census)
        });
        let census_elapsed = census_started.elapsed();
        report_pass(
            &mut performance,
            directory,
            performance::Phases {
                pass: pass_started.elapsed(),
                delivery: delivery_elapsed,
                compaction,
                retention: retention_elapsed,
                census: census_elapsed,
            },
            census.as_ref(),
            std::io::stderr(),
        );
        // The next attempt is due one interval from here, after the pass's
        // maintenance: the report names the same deadline the loop waits on.
        let deadline = Instant::now() + interval;
        let next_due = floor.map_or(interval, |floor| {
            interval.max(floor.saturating_duration_since(Instant::now()))
        });
        deferral = busy_step(verdict(&delivery).as_deref(), deferral, now(), next_due);
        // A pass that found local history busy is rescheduled, not failed:
        // the report says when the next attempt is due.
        persist_live_report(
            directory,
            startup_id,
            live,
            &delivery,
            metrics.as_ref(),
            deferral,
            std::io::stderr(),
        );
        live.wait(deadline, || stopping(cancelled));
        wait_for_floor(live, floor, || stopping(cancelled));
    }
    performance.finish(directory, std::io::stderr());
}

/// The earliest the next pass may start under a periodic publish gap of
/// `gap`: `gap` after `pass_started`, when the pass ended caught up (no
/// backlog it can move). `None`, so nothing changes, with the gap off, and
/// after a pass that left a backlog: catching one up (a restart, an
/// offline stretch, a burst) is never slowed, so only an active session's
/// fresh records wait, and they go out together once the gap has passed.
fn publish_floor(pass_started: Instant, backlog: bool, gap: Option<Duration>) -> Option<Instant> {
    gap.filter(|gap| !backlog && !gap.is_zero())
        .map(|gap| pass_started + gap)
}

/// Wait until `floor`, whatever wakes the capture thread sends meanwhile
/// (the next pass reads everything they were for), and stop waiting as soon
/// as `stopped` holds, as promptly as [`live::Shared::wait`] notices it.
fn wait_for_floor(live: &live::Shared, floor: Option<Instant>, stopped: impl Fn() -> bool) {
    let Some(floor) = floor else {
        return;
    };
    while Instant::now() < floor && !stopped() {
        live.wait(floor, &stopped);
    }
}

/// One pass's step through a run of busy passes: the deferral that follows
/// `previous` after a pass that ended with `delivery` at `now_ms`, with the
/// next attempt due `interval` later. `None` when the pass was not busy.
fn busy_step(
    delivery: Option<&str>,
    previous: Option<BusyDeferral>,
    now_ms: i64,
    interval: Duration,
) -> Option<BusyDeferral> {
    let next_attempt_ms = now_ms.saturating_add(interval.as_millis().min(i64::MAX as u128) as i64);
    BusyDeferral::after(delivery, previous, now_ms, next_attempt_ms)
}

fn report_pass(
    performance: &mut performance::Window,
    directory: &Path,
    phases: performance::Phases,
    census: Option<&Result<delivery::CensusRefresh>>,
    mut output: impl Write,
) {
    if census.is_some_and(|result| result.is_err()) {
        let _ = writeln!(
            output,
            "Session counts could not be updated. The next pass updates them."
        );
    }
    performance.record(phases, census);
    performance.report_if_due(directory, output);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Busy passes count up in a row from the first one, and any other
    /// outcome ends the run: busy, busy, ok, busy is 1, 2, 0, 1.
    #[test]
    fn busy_passes_count_a_run_and_reset_after_any_other_outcome() {
        let interval = Duration::from_secs(2);
        let mut deferral = None;
        let mut seen = Vec::new();
        for (at, outcome) in [
            (1_000, Some("database_busy")),
            (4_000, Some("database_busy")),
            (7_000, None),
            (10_000, Some("database_busy")),
        ] {
            deferral = busy_step(outcome, deferral, at, interval);
            seen.push(deferral.map(|d| (d.passes, d.since_ms, d.next_attempt_ms)));
        }
        assert_eq!(
            seen,
            [
                Some((1, 1_000, 3_000)),
                Some((2, 1_000, 6_000)),
                None,
                Some((1, 10_000, 12_000)),
            ]
        );
        // A failure other than busy also ends the run.
        let busy = busy_step(Some("database_busy"), None, 0, interval);
        assert_eq!(busy_step(Some("network"), busy, 1, interval), None);
    }

    #[test]
    fn the_periodic_publish_gap_holds_only_after_a_caught_up_pass() {
        let started = Instant::now();
        let gap = Duration::from_secs(60);
        // Off (absent or zero): no floor, the pass interval alone decides.
        for backlog in [false, true] {
            assert_eq!(publish_floor(started, backlog, None), None);
            assert_eq!(publish_floor(started, backlog, Some(Duration::ZERO)), None);
        }
        assert_eq!(pass_interval(false, false), IDLE_PASS_INTERVAL);
        assert_eq!(pass_interval(true, false), BACKLOG_PASS_INTERVAL);
        assert_eq!(pass_interval(true, true), Duration::ZERO);
        // On and caught up: the next pass starts no sooner than the gap
        // after this one started.
        assert_eq!(
            publish_floor(started, false, Some(gap)),
            Some(started + gap)
        );
        // On with a backlog left, moving or stuck: no floor, so catch-up is
        // back to back as before.
        assert_eq!(publish_floor(started, true, Some(gap)), None);
    }

    #[test]
    fn the_floor_outlasts_capture_wakes() {
        let live = std::sync::Arc::new(live::Shared::default());
        let gap = Duration::from_millis(400);
        let started = Instant::now();
        let floor = publish_floor(started, false, Some(gap));
        let waker = {
            let live = live.clone();
            std::thread::spawn(move || {
                for _ in 0..6 {
                    std::thread::sleep(Duration::from_millis(30));
                    live.signal();
                }
            })
        };
        // The loop's own wait returns at the first wake ...
        assert!(live.wait(started + Duration::from_secs(5), || false));
        assert!(started.elapsed() < gap);
        // ... the floor does not.
        wait_for_floor(&live, floor, || false);
        assert!(started.elapsed() >= gap);
        waker.join().unwrap();
        // No floor: no wait at all.
        let before = Instant::now();
        wait_for_floor(&live, None, || false);
        assert!(before.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn a_stop_ends_the_floor_wait_promptly() {
        let live = live::Shared::default();
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let floor = publish_floor(started, false, Some(Duration::from_secs(600)));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::Relaxed);
            });
            wait_for_floor(&live, floor, || stop.load(Ordering::Relaxed));
        });
        assert!(started.elapsed() < Duration::from_secs(2));
        // A stop already requested does not wait at all.
        let before = Instant::now();
        wait_for_floor(&live, floor, || true);
        assert!(before.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn census_failure_diagnostic_does_not_wait_for_a_performance_window() {
        let directory = tempfile::tempdir().unwrap();
        let mut performance = performance::Window::start();
        let mut output = Vec::new();
        report_pass(
            &mut performance,
            directory.path(),
            performance::Phases {
                pass: Duration::ZERO,
                delivery: Duration::ZERO,
                compaction: None,
                retention: Duration::ZERO,
                census: Duration::ZERO,
            },
            Some(&Err(anyhow::anyhow!("private error details"))),
            &mut output,
        );
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "Session counts could not be updated. The next pass updates them.\n"
        );
    }

    #[test]
    fn collector_pass_reports_census_failure_immediately_and_one_safe_summary() {
        let directory = tempfile::tempdir().unwrap();
        let mut performance = performance::Window::start_due();
        let mut output = Vec::new();
        report_pass(
            &mut performance,
            directory.path(),
            performance::Phases {
                pass: Duration::from_millis(11),
                delivery: Duration::from_millis(5),
                compaction: None,
                retention: Duration::from_millis(2),
                census: Duration::from_millis(3),
            },
            Some(&Err(anyhow::anyhow!(
                "secret-session /private/path payload"
            ))),
            &mut output,
        );
        let text = String::from_utf8(output).unwrap();
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some("Session counts could not be updated. The next pass updates them.")
        );
        let summary: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert_eq!(summary["operation"], "collector_performance");
        assert_eq!(summary["passes"], 1);
        assert_eq!(summary["census"]["errors"], 1);
        assert_eq!(summary["retention_elapsed_ms"], 2);
        assert_eq!(summary["census_elapsed_ms"], 3);
        assert!(lines.next().is_none());
        for private in ["secret-session", "/private/path", "payload"] {
            assert!(!text.contains(private));
        }
    }
}
