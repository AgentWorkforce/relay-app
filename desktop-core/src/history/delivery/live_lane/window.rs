//! Bound a redundant preparation to one durable capture span.
use super::*;

pub(in crate::history::delivery) fn scoped(conn: &Connection, id: &str) -> Result<bool> {
    Ok(is_session_job(conn, id)? && !is_lane(conn, id)?)
}

pub(in crate::history::delivery) struct Window {
    range: Option<(i64, i64, i64)>,
    empty: bool,
}
impl Window {
    pub(in crate::history::delivery) fn open(
        conn: &Connection,
        origin: &feed::Origin,
        job: &mut Job,
    ) -> Result<Self> {
        if !is_lane(conn, &job.id)? {
            return Ok(Self {
                range: None,
                empty: false,
            });
        }
        let range = span(conn, &job.id, origin)?;
        if let Some((_, cursor, _)) = range {
            job.cursor = cursor;
            job.config.limits = job.config.limits.clone().for_bootstrap();
        }
        Ok(Self {
            empty: range.is_none(),
            range,
        })
    }

    pub(in crate::history::delivery) fn is_empty(&self) -> bool {
        self.empty
    }

    pub(in crate::history::delivery) fn includes(
        &self,
        revision: u64,
        cursor: &mut i64,
    ) -> Result<bool> {
        if let Some((_, _, end)) = self.range {
            if feed::revision(revision)? > end {
                *cursor = end;
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(in crate::history::delivery) fn head(&self, head: u64) -> Result<i64> {
        Ok(self.range.map_or(feed::revision(head)?, |range| range.2))
    }

    pub(in crate::history::delivery) fn advance(
        &self,
        conn: &Connection,
        cursor: i64,
    ) -> Result<()> {
        if let Some((range, _, _)) = self.range {
            super::advance(conn, range, cursor)?;
        }
        Ok(())
    }
}
