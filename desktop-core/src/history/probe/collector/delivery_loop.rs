use super::{super::live, *};
mod maintenance;
mod pacing;
use maintenance::Maintenance;

/// How often caught-up history passes run while the live lane works.
const LIVE_COPY_GAP: Duration = Duration::from_secs(5);
/// How often the live lane looks for work nothing woke it for: a retry that
/// came due, or a range an earlier process left.
const LIVE_TURN_INTERVAL: Duration = Duration::from_millis(500);

/// The delivery loop: one bounded pass at a time, woken early by the capture
/// thread when local history gained something to deliver. A pass that moved
/// a backlog is followed at once; otherwise the next waits for the capture
/// thread's wake or the pass interval, whichever comes first. Under the
/// workspace policy's periodic publish gap, a pass that follows a caught-up
/// one also waits until that gap has passed since the caught-up pass
/// started, wakes or not; see [`pacing`]. The client applies any locked gap
/// it is served: Control is the only gate for which workspaces get one.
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
                deliver_live_until_stopped(
                    directory,
                    config,
                    cancelled,
                    live,
                    &maintenance,
                    &shutdown,
                )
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

/// The live lane: one turn at a time, started at once when capture stored
/// something, and otherwise every [`LIVE_TURN_INTERVAL`].
fn deliver_live_until_stopped(
    directory: &Path,
    config: &Config,
    cancelled: &AtomicBool,
    live: &live::Shared,
    maintenance: &Maintenance,
    shutdown: &AtomicBool,
) {
    let mut session: Option<worker::DrainSession> = None;
    let mut retried: Option<String> = None;
    let mut last_error: Option<Instant> = None;
    while !stopping(cancelled) && !shutdown.load(Ordering::Relaxed) {
        // Whatever capture sealed before this turn, the turn reads.
        live.clear_live();
        // True while this lane is what carries new activity.
        let attempt = (|| -> Result<bool> {
            let Some(_permit) = maintenance.read() else {
                return Ok(live.live_serving());
            };
            if session.is_none() {
                session = Some(worker::DrainSession::open(&directory.join("history.db"))?);
            }
            let session = session.as_mut().context("live delivery unavailable")?;
            let Some(id) =
                delivery::live_lane::ensure(session.connection()?, &config.job_id, now())?
            else {
                return Ok(false);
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
                return Ok(false);
            };
            let mut child = config.clone();
            child.job_id = id;
            // Reuse the production receiver, identity, scrub and dispatch path.
            passes::deliver(session, &child, cancelled, window)?;
            let status = delivery::live_lane::summary(session.connection()?, &config.job_id)?;
            Ok(status.is_some_and(|lane| lane.state == "active" && lane.failure.is_none()))
        })();
        live.set_live_serving(matches!(attempt, Ok(true)));
        if attempt.is_ok() {
            last_error = None;
        } else if !stopping(cancelled)
            && last_error.is_none_or(|last| last.elapsed() >= Duration::from_secs(60))
        {
            eprintln!("live upload pass deferred; durable queue retained");
            last_error = Some(Instant::now());
        }
        live.wait_live(Instant::now() + LIVE_TURN_INTERVAL, || {
            stopping(cancelled) || shutdown.load(Ordering::Relaxed)
        });
    }
    live.set_live_serving(false);
}

fn deliver_history_until_stopped(
    directory: &Path,
    startup_id: &str,
    config: &Config,
    cancelled: &Arc<AtomicBool>,
    live: &live::Shared,
    maintenance: &Maintenance,
) {
    let mut passes = HistoryPasses {
        directory,
        startup_id,
        config,
        cancelled,
        live,
        maintenance,
        app_data_dir: crate::history::retention::app_data_dir(),
        session: None,
        performance: performance::Window::start(),
        deferral: None,
        delivery: Ok(()),
        delivery_elapsed: Duration::ZERO,
        metrics: None,
    };
    pacing::pace(live, cancelled, &mut passes);
    passes.performance.finish(directory, std::io::stderr());
}

/// The collector's history passes, as [`pacing::pace`] drives them, with
/// what one pass leaves for its settling.
struct HistoryPasses<'a> {
    directory: &'a Path,
    startup_id: &'a str,
    config: &'a Config,
    cancelled: &'a AtomicBool,
    live: &'a live::Shared,
    maintenance: &'a Maintenance,
    app_data_dir: std::path::PathBuf,
    session: Option<worker::DrainSession>,
    performance: performance::Window,
    deferral: Option<BusyDeferral>,
    delivery: Result<()>,
    delivery_elapsed: Duration,
    metrics: Option<PassMetrics>,
}

impl pacing::Passes for HistoryPasses<'_> {
    fn run(&mut self, pass_started: Instant) -> pacing::PassEnd {
        let (directory, config, cancelled) = (self.directory, self.config, self.cancelled);
        let session = &mut self.session;
        self.delivery = (|| {
            let Some(_permit) = self.maintenance.read() else {
                return Ok(());
            };
            if session.is_none() {
                *session = Some(worker::DrainSession::open(&directory.join("history.db"))?);
            }
            deliver_captured_on(
                directory,
                config,
                false,
                cancelled,
                session.as_mut().context("delivery session unavailable")?,
            )
        })();
        self.delivery_elapsed = pass_started.elapsed();
        if stopping(cancelled) {
            return pacing::PassEnd::default();
        }
        self.metrics = PassMetrics::take();
        let metrics = self.metrics.as_ref();
        let ok = self.delivery.is_ok();
        pacing::PassEnd {
            drained: metrics.is_some(),
            ok,
            // The pass's last drain already read the queue it left; only a
            // pass that ran none reads it again.
            backlog: metrics.map_or_else(|| backlog_pending(directory, config), |m| m.backlog),
            moved: ok && metrics.is_some_and(|metrics| metrics.drain.batches_acknowledged > 0),
            unsent: metrics.is_some_and(|metrics| metrics.unsent),
        }
    }

    fn settle(&mut self, pass_started: Instant, interval: Duration, floor: Option<&pacing::Floor>) {
        let (directory, live, maintenance) = (self.directory, self.live, self.maintenance);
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
        crate::history::retention::maintain(directory, self.cancelled);
        let retention_elapsed = retention_started.elapsed();
        // The session census follows what this pass captured, so status
        // counts sessions without walking every identity the store holds.
        let census_started = Instant::now();
        let census = self.session.as_mut().map(|session| {
            session
                .connection()
                .and_then(delivery::refresh_session_census)
        });
        let census_elapsed = census_started.elapsed();
        report_pass(
            &mut self.performance,
            directory,
            performance::Phases {
                pass: pass_started.elapsed(),
                delivery: self.delivery_elapsed,
                compaction,
                retention: retention_elapsed,
                census: census_elapsed,
            },
            census.as_ref(),
            std::io::stderr(),
        );
        let next_due = pacing::next_due(interval, floor, Instant::now());
        self.deferral = busy_step(
            verdict(&self.delivery).as_deref(),
            self.deferral,
            now(),
            next_due,
        );
        // A pass that found local history busy is rescheduled, not failed:
        // the report says when the next attempt is due.
        persist_live_report(
            directory,
            self.startup_id,
            live,
            &self.delivery,
            self.metrics.as_ref(),
            self.deferral,
            std::io::stderr(),
        );
    }

    fn gap(&self) -> Option<Duration> {
        let policy = crate::workspace_policy::periodic_publish(
            &self.app_data_dir,
            &self.config.workspace_id,
        );
        publish_gap(policy, self.live.live_serving())
    }

    fn urgent(&mut self) -> bool {
        self.live.compact_due.load(Ordering::Relaxed)
            || self.maintenance.requested()
            || delivery::open_db_readonly(&self.directory.join("history.db"))
                .and_then(|conn| delivery::delete_waiting(&conn, &self.config.job_id))
                .unwrap_or(false)
    }
}

/// The least time between caught-up history passes: the policy's, and
/// [`LIVE_COPY_GAP`] while the live lane carries new activity.
fn publish_gap(policy: Option<Duration>, live_serving: bool) -> Option<Duration> {
    policy.max(live_serving.then_some(LIVE_COPY_GAP))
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

    #[test]
    fn the_live_lane_spaces_history_copies_only_while_it_works() {
        let long = Some(Duration::from_secs(60));
        let short = Some(Duration::from_secs(1));
        assert_eq!(publish_gap(None, false), None);
        assert_eq!(publish_gap(short, false), short);
        assert_eq!(publish_gap(None, true), Some(LIVE_COPY_GAP));
        assert_eq!(publish_gap(short, true), Some(LIVE_COPY_GAP));
        assert_eq!(publish_gap(long, true), long);
    }

    /// One capture wakes both lanes, and neither takes the other's wake.
    #[test]
    fn a_capture_wakes_each_lane_once() {
        let live = live::Shared::default();
        let soon = || Instant::now() + Duration::from_millis(20);
        live.signal();
        live.clear();
        assert!(!live.wait(soon(), || false));
        assert!(live.wait_live(soon(), || false));
        assert!(!live.wait_live(soon(), || false));
        live.signal();
        live.clear_live();
        assert!(!live.wait_live(soon(), || false));
        assert!(live.wait(soon(), || false));
    }

    #[test]
    fn a_waiting_live_lane_starts_as_soon_as_capture_signals() {
        let live = live::Shared::default();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                let started = Instant::now();
                let woken = live.wait_live(started + Duration::from_secs(10), || false);
                (woken, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(50));
            live.signal();
            let (woken, waited) = waiting.join().unwrap();
            assert!(woken && waited < Duration::from_secs(2), "{waited:?}");
        });
    }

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
