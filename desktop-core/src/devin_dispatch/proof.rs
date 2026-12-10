//! The native ancestry and owned-child proof, independent of socket and
//! account policy. The concrete evidence reader uses kernel process data and
//! private macOS code signatures; names and argv alone are never authority.
use std::path::{Path, PathBuf};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: i32,
    pub uid: u32,
    pub parent: i32,
    pub start: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub helper: Process,
    pub controller: Process,
    pub child: Process,
    pub native: Process,
}
pub struct Expected<'a> {
    pub helper: &'a Path,
    pub arguments: &'a [String],
    pub native: &'a Path,
    pub runtime: &'a Path,
}
pub trait Evidence {
    fn process(&self, pid: i32) -> Option<Process>;
    fn executable(&self, pid: i32) -> Option<PathBuf>;
    fn arguments(&self, pid: i32) -> Vec<String>;
    fn trusted_relay_helper(&self, pid: i32, expected: &Path) -> bool;
    fn signed_native(&self, pid: i32) -> bool;
    fn signed_runtime(&self, pid: i32) -> bool;
    fn holds_session(&self, pid: i32, session: &str) -> bool;
    fn same_file(&self, actual: &Path, expected: &Path) -> bool;
}
fn image(evidence: &dyn Evidence, pid: i32, expected: &Path) -> bool {
    evidence
        .executable(pid)
        .is_some_and(|actual| evidence.same_file(&actual, expected))
}
/// The Core is the controller; its process birth is independently obtained,
/// never accepted from the helper request. Child identity is checked again
/// when the current policy is admitted, immediately before submission.
pub fn verify_parent(
    evidence: &dyn Evidence,
    expected: &Expected<'_>,
    uid: u32,
    helper_pid: i32,
    controller: Process,
) -> Option<(Process, Process)> {
    if controller.uid != uid || controller.pid <= 0 || controller.start == 0 {
        return None;
    }
    let helper = evidence
        .process(helper_pid)
        .filter(|p| p.pid == helper_pid && p.uid == uid && p.start != 0)?;
    let native = evidence
        .process(helper.parent)
        .filter(|p| p.uid == uid && p.start != 0)?;
    if !image(evidence, helper.pid, expected.helper)
        || !image(evidence, native.pid, expected.native)
        || evidence.arguments(helper.pid).get(1..) != Some(expected.arguments)
        || !evidence.trusted_relay_helper(helper.pid, expected.helper)
        || !evidence.signed_native(native.pid)
    {
        return None;
    }
    for p in [&helper, &native, &controller] {
        if evidence.process(p.pid).as_ref() != Some(p) {
            return None;
        }
    }
    Some((helper, native))
}
pub fn verify(
    evidence: &dyn Evidence,
    expected: &Expected<'_>,
    uid: u32,
    helper_pid: i32,
    child_pid: i32,
    session: &str,
    controller: Process,
) -> Option<Verified> {
    if !valid_session(session)
        || controller.uid != uid
        || controller.start == 0
        || controller.pid <= 0
    {
        return None;
    }
    let helper = evidence
        .process(helper_pid)
        .filter(|p| p.pid == helper_pid && p.uid == uid && p.start != 0)?;
    let native = evidence
        .process(helper.parent)
        .filter(|p| p.uid == uid && p.start != 0)?;
    let child = evidence
        .process(child_pid)
        .filter(|p| p.pid == child_pid && p.uid == uid && p.start != 0 && p.parent == helper.pid)?;
    if !image(evidence, helper.pid, expected.helper)
        || !image(evidence, native.pid, expected.native)
        || !image(evidence, child.pid, expected.runtime)
        || evidence.arguments(helper.pid).get(1..) != Some(expected.arguments)
        || evidence.arguments(child.pid).get(1..)
            != Some(["acp".into(), "--process-model".into(), "in-process".into()].as_slice())
        || !evidence.trusted_relay_helper(helper.pid, expected.helper)
        || !evidence.signed_native(native.pid)
        || !evidence.signed_runtime(child.pid)
        || !evidence.holds_session(child.pid, session)
    {
        return None;
    }
    let result = Verified {
        helper,
        controller,
        child,
        native,
    };
    for p in [
        &result.helper,
        &result.controller,
        &result.child,
        &result.native,
    ] {
        if evidence.process(p.pid).as_ref() != Some(p) {
            return None;
        }
    }
    Some(result)
}
fn valid_session(id: &str) -> bool {
    let b = id.as_bytes();
    (2..=128).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}
#[cfg(test)]
#[path = "proof_tests.rs"]
mod tests;
