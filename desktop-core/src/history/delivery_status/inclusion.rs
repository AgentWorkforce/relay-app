//! Whether particular sessions upload, read from the install's store for
//! just those sessions.
use super::*;
use crate::history::delivery;
use std::time::Duration;

/// A session's identity, for a core with no upload queue to name it.

/// One session's place in the install's uploads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inclusion {
    /// A person can select it: the store holds it and it is no other
    /// session's subagent.
    pub selectable: bool,
    /// The install uploads it: it is not withheld, and a selected-sessions
    /// job counts it among its members.
    pub included: bool,
    /// A saved user choice that automatic relay registration must not reverse.
    pub explicitly_excluded: bool,
    /// Cloud confirmed deletion under the person's explicit deletion consent.
    pub deleted_from_cloud: bool,
}

/// The sessions a person excluded (Hide, or Upload off): saved denials,
/// never the sharing mode's automatic withholds.
pub fn person_excluded(directory: &Path) -> Result<std::collections::HashSet<SessionIdentity>> {
    let conn = delivery::open_db_readonly(&directory.join("history.db"))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(delivery::user_exclusions(&conn)?.into_iter().collect())
}

/// The sessions a person kept off in the installs retained under `root`
/// but attached nowhere: signed out (`signed-out.json` beside their
/// `history.db`), or decommissioned by an older build's disconnect (a
/// `history.db` with neither that nor `config.json`). Sign-out and
/// disconnect keep their stores, and with them a person's exclusions and
/// Cloud-confirmed deletions. `attached` (another workspace's install) is
/// not retained. None there: none. Any that cannot be read fails it all.
pub fn retained_person_excluded(
    root: &Path,
    attached: Option<&Path>,
) -> Result<std::collections::HashSet<SessionIdentity>> {
    let mut excluded = std::collections::HashSet::new();
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(excluded),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let directory = entry?.path();
        if attached.is_some_and(|attached| attached == directory) {
            continue;
        }
        let signed_out = directory.join("signed-out.json").try_exists()?;
        let decommissioned = !signed_out
            && directory.join("history.db").try_exists()?
            && !directory.join("config.json").try_exists()?;
        if signed_out || decommissioned {
            excluded.extend(person_excluded(&directory)?);
            excluded.extend(deleted_from_cloud(&directory)?);
        }
    }
    Ok(excluded)
}

/// The sessions whose uploads Cloud confirmed deleted (`deleted-uploads.json`).
/// This journal is saved only after Cloud confirms deletion. A missing
/// journal means none; an unreadable or malformed one must fail closed.
fn deleted_from_cloud(directory: &Path) -> Result<std::collections::HashSet<SessionIdentity>> {
    let tombstones: std::collections::BTreeMap<String, Vec<SessionIdentity>> =
        match std::fs::read(directory.join("deleted-uploads.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => return Err(error.into()),
        };
    Ok(tombstones.into_values().flatten().collect())
}

/// A core without the `history` feature keeps no store to read.

/// What the install shares, and each of `sessions`' [`Inclusion`], in order.
pub fn inclusion(
    directory: &Path,
    sessions: &[SessionIdentity],
) -> Result<(SharingMode, Vec<Inclusion>)> {
    let config = read_config(directory)?;
    let conn = delivery::open_db_readonly(&directory.join("history.db"))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let scoped = delivery::is_session_job(&conn, &config.job_id)?;
    let deleted = deleted_from_cloud(directory)?;
    let read = sessions
        .iter()
        .map(|identity| {
            Ok(Inclusion {
                selectable: delivery::is_selectable(&conn, identity)?,
                explicitly_excluded: delivery::is_explicitly_excluded(&conn, identity)?,
                deleted_from_cloud: deleted.contains(identity),
                included: delivery::is_shareable(&conn, identity)?
                    && (!scoped
                        || delivery::job_session_included(&conn, &config.job_id, identity)?),
            })
        })
        .collect::<Result<_>>()?;
    Ok((mode(&config), read))
}
