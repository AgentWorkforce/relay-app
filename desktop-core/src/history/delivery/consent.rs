//! Transaction-scoped privacy and selected membership checks.
use super::*;

/// Consent for the records of one batch, read inside one transaction: the
/// job's mode once, and each session's stored exclusion and membership once,
/// however many of the batch's records name it. It lives no longer than the
/// transaction that built it, so it answers exactly as a point query per
/// record in that transaction would, including the recheck immediately
/// before dispatch.
pub(super) struct Consent<'a> {
    conn: &'a Connection,
    job_id: &'a str,
    parent_id: Option<String>,
    selection: &'a ExportSelection,
    scoped: bool,
    excluded: HashMap<(String, String), bool>,
    members: HashMap<(String, String), bool>,
}
impl<'a> Consent<'a> {
    pub(super) fn new(
        conn: &'a Connection,
        job_id: &'a str,
        selection: &'a ExportSelection,
    ) -> Result<Self> {
        let parent_id = live_lane::parent(conn, job_id)?;
        let scoped = is_session_job(conn, parent_id.as_deref().unwrap_or(job_id))?;
        Ok(Self {
            conn,
            job_id,
            parent_id,
            selection,
            scoped,
            excluded: HashMap::new(),
            members: HashMap::new(),
        })
    }
    /// [`excluded`], remembered per session.
    fn excluded(&mut self, source: &str, session: Option<&str>) -> Result<bool> {
        let Some(session_id) = session else {
            return Ok(!self.selection.sessionless);
        };
        if self
            .selection
            .excluded_sessions
            .iter()
            .any(|id| id.source == source && id.session_id == session_id)
        {
            return Ok(true);
        }
        let key = (source.to_owned(), session_id.to_owned());
        if let Some(&excluded) = self.excluded.get(&key) {
            return Ok(excluded);
        }
        let excluded = self
            .conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM delivery_exclusions WHERE source=? AND session_id=?)",
            )?
            .query_row(params![source, session_id], |row| row.get::<_, bool>(0))?
            || in_unshared_folder(self.conn, source, session_id)?
            // A job sharing every session sends a Grok Bot session only once
            // the person turned it on; a session job's membership is that.
            || (!self.scoped && opt_in::awaits(self.conn, source, session_id)?);
        self.excluded.insert(key, excluded);
        Ok(excluded)
    }
    /// Whether the stored exclusions or the job's own selection withhold the
    /// record, or the child session a relationship discloses.
    pub(super) fn record_excluded(&mut self, record: &HistoryExportRecord) -> Result<bool> {
        self.scope_excluded(&RecordScope::of(record))
    }
    fn scope_excluded(&mut self, record: &RecordScope<'_>) -> Result<bool> {
        if self.excluded(record.source, record.session_id)? {
            return Ok(true);
        }
        if record.kind == "relationship" {
            if let Some(child) = record.child_session_id {
                return self.excluded(record.source, Some(child));
            }
        }
        Ok(false)
    }
    /// Whether `session` is a member of this session job.
    fn member(&mut self, source: &str, session: Option<&str>) -> Result<bool> {
        let Some(session_id) = session else {
            return Ok(false);
        };
        let key = (source.to_owned(), session_id.to_owned());
        if let Some(&member) = self.members.get(&key) {
            return Ok(member);
        }
        let member = self
            .conn
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM delivery_session_members WHERE job_id=? AND source=? AND session_id=?)")?
            .query_row(params![self.parent_id.as_deref().unwrap_or(self.job_id), source, session_id], |row| row.get::<_, bool>(0))?;
        self.members.insert(key, member);
        Ok(member)
    }
    /// A session job sends only its members' records, and a relationship
    /// only when its child is a member too, so it cannot disclose a private
    /// child through a public parent. Every record of any other job is allowed.
    fn allowed(&mut self, record: &RecordScope<'_>) -> Result<bool> {
        if !self.scoped {
            return Ok(true);
        }
        if !self.member(record.source, record.session_id)? {
            return Ok(false);
        }
        if record.kind == "relationship" {
            if let Some(child) = record.child_session_id {
                return self.member(record.source, Some(child));
            }
        }
        Ok(true)
    }
    pub(super) fn admits(&mut self, record: &RecordScope<'_>) -> Result<bool> {
        Ok(!self.scope_excluded(record)? && self.allowed(record)?)
    }
    pub(super) fn admits_all(&mut self, records: &[StoredRecord]) -> Result<bool> {
        for record in records {
            if !self.admits(&record.scope())? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
