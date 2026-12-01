//! Coalesce only observed, sealed coverage; never bridge a historical gap.
use super::*;

pub(super) fn seal_open(
    conn: &Connection,
    job: &str,
    head: ai_hist::Watermark,
    owner: &str,
    prior_process: bool,
) -> Result<()> {
    let query = if prior_process {
        "SELECT id FROM delivery_live_ranges WHERE job_id=? AND end<0 AND feed_epoch=? AND capture_owner<>? LIMIT 1"
    } else {
        "SELECT id FROM delivery_live_ranges WHERE job_id=? AND end<0 AND feed_epoch=? AND capture_owner=? LIMIT 1"
    };
    loop {
        let id: Option<i64> = conn
            .query_row(query, params![job, head.epoch as i64, owner], |r| r.get(0))
            .optional()?;
        let Some(id) = id else { break };
        conn.execute(
            "UPDATE delivery_live_ranges SET end=? WHERE id=?",
            params![revision(head.revision)?, id],
        )?;
        coalesce(conn, id)?;
    }
    Ok(())
}

pub(super) fn coalesce(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM delivery_live_ranges WHERE id=? AND end>=0 AND cursor>=end",
        [id],
    )?;
    // Only the newly sealed interval can introduce a new overlap. Do not run
    // a quadratic all-pairs search across old disjoint spans on every capture.
    // One neighboring interval at a time also keeps memory bounded. Prepared
    // bodies and wire identities are independent and remain unchanged.
    loop {
        let pair = conn
            .query_row(
                "SELECT r.id,MIN(p.start,r.start),MIN(p.cursor,r.cursor),MAX(p.end,r.end)
            FROM delivery_live_ranges p JOIN delivery_live_ranges r
            ON p.job_id=r.job_id AND p.feed_epoch=r.feed_epoch AND p.id<>r.id
            WHERE p.id=? AND p.end>=0 AND r.end>=0 AND p.cursor<=r.end AND r.cursor<=p.end LIMIT 1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((remove, start, cursor, end)) = pair else {
            break;
        };
        conn.execute(
            "UPDATE delivery_live_ranges SET start=?,cursor=?,end=? WHERE id=?",
            params![start, cursor, end, id],
        )?;
        conn.execute("DELETE FROM delivery_live_ranges WHERE id=?", [remove])?;
    }
    Ok(())
}
