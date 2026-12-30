//! What renewing a workspace session came to.
use super::StoredAuth;

/// Why a renewal produced no session, as an allowlisted code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenewalFailure {
    /// No Agent Relay sign-in with time left (`renewal_bearer`).
    NoCloudSession,
    /// Cloud refused the person or workspace (401, 403, 404), or issued
    /// no usable session; or the workspace's own History refused its
    /// sign-in.
    CloudRefused,
    /// Cloud, or the workspace's own History, did not answer, was rate
    /// limiting (429) or was failing (5xx).
    CloudUnreachable,
    /// Cloud issued a session for another organization or workspace, or the
    /// Agent Relay sign-in is another person's now.
    WrongDestination,
}

impl RenewalFailure {
    pub fn code(self) -> &'static str {
        match self {
            RenewalFailure::NoCloudSession => "no_cloud_session",
            RenewalFailure::CloudRefused => "cloud_refused",
            RenewalFailure::CloudUnreachable => "cloud_unreachable",
            RenewalFailure::WrongDestination => "wrong_destination",
        }
    }

    pub fn parse(code: &str) -> Option<RenewalFailure> {
        [
            RenewalFailure::NoCloudSession,
            RenewalFailure::CloudRefused,
            RenewalFailure::CloudUnreachable,
            RenewalFailure::WrongDestination,
        ]
        .into_iter()
        .find(|failure| failure.code() == code)
    }
}

/// What one renewal did.
#[derive(Debug)]
pub enum Renewal {
    /// A new session is saved.
    Renewed(StoredAuth),
    /// The workspace's History is another one now. This is its session, for
    /// the same organization, workspace and person, and not saved yet: the
    /// caller saves it when it moves the install.
    Moved(StoredAuth),
    /// Cloud names no other History than the install's.
    Unmoved,
    /// Another process holds this stage's rotation lock; the next pass retries.
    Busy,
    Failed(RenewalFailure),
}
