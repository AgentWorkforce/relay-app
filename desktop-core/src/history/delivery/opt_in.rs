//! Sources whose sessions upload only once a person turns each one on, even
//! when the sharing mode uploads every session (`all` or `new`, including a
//! mode the organization enforces).
//!
//! Grok Bot (`grok-bot`) sessions are mostly the owner's chat and voice
//! transcripts, so this is a privacy floor: in a job that shares every
//! session, such a session is withheld until the person turns its Upload on,
//! which records an opt-in here, and Upload off removes it. A
//! selected-sessions job is unaffected: membership is already that choice.
//!
//! The rule is computed, not only written down: the capture records a new
//! session before this desktop could write an exclusion for it, so consent
//! reads this table whenever a record of such a source is offered, prepared,
//! claimed or dispatched. A store without the table (opened read-only before
//! the collector upgraded it) holds no opt-ins, so it fails closed.
use super::*;

/// The sources [`requires_opt_in`] names.
pub const OPT_IN_SOURCES: &[&str] = &["grok-bot"];

/// Whether `source`'s sessions upload under a sharing-everything mode only
/// once a person turns each one on.
pub fn requires_opt_in(source: &str) -> bool {
    OPT_IN_SOURCES.contains(&source)
}

const TABLE: &str = "delivery_upload_opt_ins";

/// The key an opt-in is recorded under: the bot, not the week. With weekly
/// Grok Bot sessions (ai-hist `AI_HIST_GROK_BOT_WEEKLY=1`, ids
/// `<bot id>@<YYYY>-W<ww>`), turning one week on turns its bot on, so a new
/// week of an opted-in bot uploads without another choice, and turning one
/// week off turns the bot off. Any other id is its own key.
pub(super) fn opt_in_key(session_id: &str) -> &str {
    match session_id.rsplit_once('@') {
        Some((bot, week)) if !bot.is_empty() && is_iso_week(week) => bot,
        _ => session_id,
    }
}

fn is_iso_week(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 8
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && &bytes[4..6] == b"-W"
        && bytes[6..].iter().all(u8::is_ascii_digit)
}

/// Creates the opt-in table. An older build ignores it, and keeps honouring
/// the automatic exclusions written beside it.
pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_upload_opt_ins (
            source TEXT NOT NULL, session_id TEXT NOT NULL, PRIMARY KEY(source,session_id)
        ) WITHOUT ROWID;",
    )?;
    Ok(())
}

/// Whether the person turned `session`'s Upload on under a sharing-everything
/// mode, and has not turned it off since.
pub fn is_opted_in(conn: &Connection, session: &SessionIdentity) -> Result<bool> {
    opted_in(conn, &session.source, &session.session_id)
}

fn opted_in(conn: &Connection, source: &str, session_id: &str) -> Result<bool> {
    if !conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)")?
        .query_row([TABLE], |row| row.get::<_, bool>(0))?
    {
        return Ok(false);
    }
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM delivery_upload_opt_ins WHERE source=? AND session_id=?)",
        )?
        .query_row(params![source, opt_in_key(session_id)], |row| {
            row.get::<_, bool>(0)
        })?)
}

/// Whether a job that shares every session withholds `session_id` of
/// `source` until the person turns it on. Every other source: never.
pub(super) fn awaits(conn: &Connection, source: &str, session_id: &str) -> Result<bool> {
    Ok(requires_opt_in(source) && !opted_in(conn, source, session_id)?)
}

/// [`awaits`] for one identity.
pub fn awaits_opt_in(conn: &Connection, session: &SessionIdentity) -> Result<bool> {
    awaits(conn, &session.source, &session.session_id)
}

/// Whether `session`'s row says it waits for the person to turn it on: a job
/// sharing every session (not `scoped`) withholds it under the opt-in floor,
/// and the person has not turned it off themselves, which a row says as it
/// says any other.
pub fn needs_opt_in(conn: &Connection, session: &SessionIdentity, scoped: bool) -> Result<bool> {
    if scoped || !awaits_opt_in(conn, session)? {
        return Ok(false);
    }
    // A store from before denials were told apart reads every exclusion as
    // the person's, as its upgrade does.
    let denial = if schema::column_exists(conn, "delivery_exclusions", "explicit_deny")? {
        "SELECT EXISTS(SELECT 1 FROM delivery_exclusions WHERE source=? AND session_id=? AND explicit_deny=1)"
    } else {
        "SELECT EXISTS(SELECT 1 FROM delivery_exclusions WHERE source=? AND session_id=?)"
    };
    Ok(!conn
        .prepare_cached(denial)?
        .query_row(params![session.source, session.session_id], |row| {
            row.get::<_, bool>(0)
        })?)
}

/// Records or removes the person's opt-in for `session`, a session of an
/// [`OPT_IN_SOURCES`] source (any other is ignored).
///
/// Opting in releases records a live all-sources job has already stepped
/// over, so, like removing an exclusion, it is refused while one is live:
/// the caller cancels it first and starts a new generation afterwards, which
/// backfills the session. Opting out withholds from the next check on, and
/// fences every claim so a batch is rechecked before it is dispatched.
pub fn set_opted_in(conn: &Connection, session: &SessionIdentity, value: bool) -> Result<()> {
    if !requires_opt_in(&session.source) {
        return Ok(());
    }
    let tx = write_transaction(conn)?;
    init(&tx)?;
    if value == opted_in(&tx, &session.source, &session.session_id)? {
        return Ok(());
    }
    if value {
        let live = tx
            .prepare("SELECT id FROM delivery_jobs WHERE state <> 'cancelled'")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in live {
            let root = live_lane::parent(&tx, &id)?.unwrap_or(id);
            ensure!(
                is_session_job(&tx, &root)?,
                "DELIVERY_GENERATION_REQUIRED: cancel affected delivery jobs before opting a session in, then create new jobs to backfill skipped history"
            );
        }
        tx.execute(
            "INSERT OR IGNORE INTO delivery_upload_opt_ins(source,session_id) VALUES (?,?)",
            params![session.source, opt_in_key(&session.session_id)],
        )?;
    } else {
        tx.execute(
            "DELETE FROM delivery_upload_opt_ins WHERE source=? AND session_id=?",
            params![session.source, opt_in_key(&session.session_id)],
        )?;
        tx.execute("UPDATE delivery_jobs SET fence=fence+1,worker_id=NULL,lease_until_ms=NULL WHERE state <> 'cancelled'", [])?;
        tx.execute(
            "UPDATE delivery_batches SET state='pending' WHERE state='leased'",
            [],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Every session the store holds of an [`OPT_IN_SOURCES`] source, read by
/// seeking to each source in the store's `(source, session_id)` order.
pub fn opt_in_session_identities(conn: &Connection) -> Result<Vec<SessionIdentity>> {
    let store = feed::store(conn)?;
    let mut identities = Vec::new();
    for source in OPT_IN_SOURCES {
        let mut after = ai_hist::SessionIdentity::new(*source, "");
        'pages: loop {
            let page = store.session_identities(
                ai_hist::IdentityQuery::default()
                    .limit(1_000)
                    .after(after.clone()),
            )?;
            let Some(last) = page.last().cloned() else {
                break;
            };
            for identity in page {
                if identity.source_name != *source {
                    break 'pages;
                }
                identities.push(SessionIdentity {
                    source: identity.source_name,
                    session_id: identity.session_id,
                });
            }
            after = last;
        }
    }
    Ok(identities)
}

/// The sessions a job sharing every session withholds now: [`awaits_opt_in`]
/// for each of [`opt_in_session_identities`].
pub fn awaiting_opt_in(conn: &Connection) -> Result<Vec<SessionIdentity>> {
    let mut awaiting = Vec::new();
    for identity in opt_in_session_identities(conn)? {
        if awaits_opt_in(conn, &identity)? {
            awaiting.push(identity);
        }
    }
    Ok(awaiting)
}

#[cfg(test)]
mod tests;
