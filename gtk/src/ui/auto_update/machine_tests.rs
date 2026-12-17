//! The schedule's steps (`machine`), each as the app takes it.
use super::machine::{Prepared, Schedule, Scheduling};
use super::policy::{Hold, HANDOVER_WAIT};
use super::tests::release;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn scheduled(version: &str) -> (Schedule, u64) {
    let mut schedule = Schedule::default();
    let Scheduling::New(generation) = schedule.plan_install(release(version, true)) else {
        panic!("a first plan schedules");
    };
    (schedule, generation)
}

#[test]
fn a_plan_that_turns_manual_mid_schedule_cancels_the_install() {
    let (mut schedule, generation) = scheduled("2026.12.14");
    // The next check plans Manual (or Off, Refused, GaveUp): the app cancels.
    assert_eq!(schedule.cancel().as_deref(), Some("2026.12.14"));
    assert_eq!(schedule.due(generation, Some("2026.12.14")), None);
    assert_eq!(schedule.start(generation, false), None);
    assert!(schedule.installing.is_none());
}

#[test]
fn every_new_schedule_sends_its_notice_again() {
    let (mut schedule, _) = scheduled("2026.12.14");
    assert_eq!(schedule.plan_install(release("2026.12.14", true)), Scheduling::Unchanged);
    // After Later.
    schedule.cancel();
    assert!(matches!(schedule.plan_install(release("2026.12.14", true)), Scheduling::New(_)));
    // After a failed install.
    let Scheduling::Unchanged = schedule.plan_install(release("2026.12.14", true)) else {
        panic!("still scheduled");
    };
    let generation = schedule.generation;
    assert!(schedule.start(generation, false).is_some());
    assert_eq!(schedule.finish().as_deref(), Some("2026.12.14"));
    assert!(matches!(schedule.plan_install(release("2026.12.14", true)), Scheduling::New(_)));
}

#[test]
fn a_hold_found_after_staging_keeps_the_staged_release_and_waits() {
    let (mut schedule, generation) = scheduled("2026.12.14");
    assert!(schedule.start(generation, false).is_some());
    let tree = PathBuf::from("/installs/2026.12.14/agent-relay");
    assert!(schedule.staged(generation, "2026.12.14", tree.clone()));
    // Read again just before the restart: the person came back.
    assert!(schedule.held(generation));
    assert!(schedule.installing.is_none());
    assert_eq!(schedule.prepared_tree("2026.12.14"), Some(tree));
    assert_eq!(schedule.prepared_tree("2026.12.15"), None);
    // The next due moment starts again from the staged tree.
    assert_eq!(schedule.due(generation, Some("2026.12.14")).map(|r| r.version), Some("2026.12.14".into()));
    assert!(schedule.start(generation, false).is_some());
}

#[test]
fn a_failed_install_does_not_reuse_its_staged_release() {
    let (mut schedule, generation) = scheduled("2026.12.14");
    schedule.start(generation, false);
    schedule.staged(generation, "2026.12.14", PathBuf::from("/tree"));
    schedule.finish();
    assert_eq!(schedule.prepared_tree("2026.12.14"), None);
    // A manual release's package stays for Update now.
    schedule.ready("2026.12.14", Prepared::Package(PathBuf::from("/p.deb")));
    schedule.finish();
    assert!(schedule.prepared.is_some());
}

#[test]
fn only_one_install_runs_at_a_time() {
    let (mut schedule, generation) = scheduled("2026.12.14");
    // The person's own install is running.
    assert_eq!(schedule.start(generation, true), None);
    assert!(schedule.start(generation, false).is_some());
    assert_eq!(schedule.start(generation, false), None);
    assert_eq!(schedule.plan_install(release("2026.12.15", true)), Scheduling::Busy);
    // Update during it: the app's busy guard refuses; Later leaves it.
    assert_eq!(schedule.installing.as_deref(), Some("2026.12.14"));
}

#[test]
fn a_different_release_on_offer_cancels_the_scheduled_one() {
    let (mut schedule, generation) = scheduled("2026.12.14");
    assert_eq!(schedule.due(generation, Some("2026.12.15")), None);
    assert!(schedule.current.is_none());
    let (mut schedule, generation) = scheduled("2026.12.14");
    // Nothing on offer any more (Update chosen, or the check failed).
    assert_eq!(schedule.due(generation, None), None);
    assert!(schedule.current.is_none());
    let (mut schedule, generation) = scheduled("2026.12.14");
    assert!(schedule.due(generation, Some("2026.12.14")).is_some());
}

#[test]
fn the_handover_allowance_starts_again_whenever_nothing_is_in_flight() {
    let (mut schedule, generation) = scheduled("2026.12.14");
    let start = Instant::now();
    let later = start + HANDOVER_WAIT - Duration::from_secs(1);
    assert_eq!(schedule.weigh(generation, false, true, false, start), Some(Err(Hold::Spawn)));
    assert_eq!(schedule.weigh(generation, false, false, true, later), Some(Err(Hold::Upload)));
    // A moment with nothing in flight clears it.
    assert_eq!(schedule.weigh(generation, true, false, false, later), Some(Err(Hold::Window)));
    let after = later + Duration::from_secs(2);
    assert_eq!(schedule.weigh(generation, false, true, false, after), Some(Err(Hold::Spawn)));
    // Without the reset the allowance would have run out by now.
    assert_eq!(
        schedule.handover_waited(generation, true, after + Duration::from_secs(1)),
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        schedule.weigh(generation, false, true, false, after + HANDOVER_WAIT),
        Some(Ok(()))
    );
    // A cancelled schedule is not weighed.
    schedule.cancel();
    assert_eq!(schedule.weigh(generation, false, false, false, after), None);
}

#[test]
fn a_ready_notice_goes_out_once_per_version() {
    let mut schedule = Schedule::default();
    assert!(schedule.ready("2026.12.14", Prepared::Verified));
    assert!(!schedule.ready("2026.12.14", Prepared::Verified));
    assert!(schedule.ready("2026.12.15", Prepared::Verified));
}
