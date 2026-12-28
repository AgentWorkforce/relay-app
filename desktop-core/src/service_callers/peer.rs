//! Who is calling (`docs/service-callers.md` sections 4 and 6). The bridge
//! admits only this user's connections; these checks repeat that on the
//! calling process and keep management away from session and spawned
//! process trees.

use super::host::Attestation;
use super::host::Host;
use super::Class;

/// How far up the process tree a management peer is walked.
const ANCESTORS: usize = 64;

/// Who asked for a management change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Initiator {
    /// A peer the operating system attests as this app's signed code: it
    /// may decide, enable, disable and revoke, and its provision or
    /// rotation proceeds at once.
    App,
    /// Every other peer, the probe included: a provision or rotation waits
    /// for the person in Settings, and app-only changes are refused.
    Probe,
}

/// Whether peer verification is available. On Windows the transport's
/// owner-only, local named pipe and kernel-reported client PID establish
/// the peer; process-table checks below are additional evidence, not a
/// replacement for the pipe DACL and connection-bound challenge.
pub(crate) fn available() -> Result<(), Class> {
    #[cfg(test)]
    if UNAVAILABLE.with(std::cell::Cell::get) {
        return Err(Class::PeerCheckUnavailable);
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// A failpoint for loss of the peer-verification capability on this thread.
    pub(crate) static UNAVAILABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A caller's transport-attested PID, with a process-owner recheck where
/// readable. Windows already admits only the pipe owner's user; a process
/// that has exited or cannot be queried does not invalidate that admission
/// (`docs/service-callers-auth.md` section 9.1).
pub(crate) fn caller(host: &dyn Host, peer_pid: Option<i32>) -> Result<(), Class> {
    available()?;
    let pid = peer_pid
        .filter(|pid| *pid > 0)
        .ok_or(Class::PeerUnreadable)?;
    match host.process(pid) {
        Some(process) if process.uid != host.current_uid() => Err(Class::PeerUidMismatch),
        Some(_) => Ok(()),
        None if cfg!(windows) => Ok(()),
        None => Err(Class::PeerUnreadable),
    }
}

/// A management call: no secret, this user, outside every session and
/// spawned process tree.
pub(crate) fn management(
    host: &dyn Host,
    peer_pid: Option<i32>,
    secret_given: bool,
) -> Result<Initiator, Class> {
    available()?;
    if secret_given {
        return Err(Class::SecretOnManagement);
    }
    caller(host, peer_pid)?;
    let pid = peer_pid.ok_or(Class::PeerUnreadable)?;
    if host.in_session(pid) {
        return Err(Class::PeerInSessionTree);
    }
    let spawned: Vec<(i32, u64)> = host
        .account()
        .and(host.workspace())
        .map(|workspace| {
            host.spawned(&workspace)
                .into_iter()
                .filter_map(|spawned| spawned.process)
                .collect()
        })
        .unwrap_or_default();
    let mut current = Some(pid);
    for _ in 0..ANCESTORS {
        let Some(pid) = current.filter(|pid| *pid > 1) else {
            break;
        };
        let Some(process) = host.process(pid) else {
            break;
        };
        if spawned.contains(&(process.pid, process.start)) {
            return Err(Class::PeerInSessionTree);
        }
        current = Some(process.parent);
    }
    // Only the operating system's attestation makes the app; a file or
    // process name never does.
    Ok(match host.attest_app_peer(pid) {
        Attestation::App => Initiator::App,
        Attestation::NotApp | Attestation::Unavailable => Initiator::Probe,
    })
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::service_callers::host::CoreHost;

    #[tokio::test]
    async fn a_windows_pipe_peer_is_checked_without_a_process_table() {
        use agent_relay_node::relay::transport::CoreStream;
        let (server, _client) = CoreStream::pair().await.unwrap();
        let credentials = server.peer_credentials().unwrap();
        assert_eq!(credentials.pid, Some(std::process::id() as i32));
        assert_eq!(
            credentials.uid,
            agent_relay_node::relay::peer::current_uid()
        );
        let host = CoreHost::default();
        assert_eq!(caller(&host, credentials.pid), Ok(()));
        assert_eq!(caller(&host, None), Err(Class::PeerUnreadable));
        assert_eq!(caller(&host, Some(0)), Err(Class::PeerUnreadable));
        assert_eq!(caller(&host, Some(-1)), Err(Class::PeerUnreadable));
        assert_eq!(
            management(&host, credentials.pid, false),
            Err(Class::PeerInSessionTree),
        );
        assert_eq!(
            management(&host, credentials.pid, true),
            Err(Class::SecretOnManagement),
        );
        assert_eq!(available(), Ok(()));
    }
}
