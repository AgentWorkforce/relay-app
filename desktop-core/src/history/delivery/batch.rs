//! Persisting bounded batches from the change feed.
use super::*;

fn batch_template(conn: &Connection, job: &Job) -> Result<HistoryExportBatch> {
    let origin_id = feed::Origin::read(conn)?.origin_id;
    let batch_id = conn.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
    Ok(HistoryExportBatch {
        schema_version: EXPORT_SCHEMA_VERSION,
        origin_id,
        batch_id,
        job_id: job.id.clone(),
        generation: job.generation,
        destination_id: job.config.destination_id.clone(),
        instance_id: job.config.instance_id.clone(),
        account_id: job.config.account_id.clone(),
        mapping_version: job.config.mapping_version.clone(),
        records: Vec::new(),
    })
}
/// Persist a batch whose records account for the feed up to `feed_end`, and
/// raise the origin's highest issued revision to cover it.
pub(super) fn insert_batch(
    conn: &Connection,
    batch: &HistoryExportBatch,
    feed_end: i64,
    now: i64,
) -> Result<()> {
    let payload = serde_json::to_string(batch)?;
    conn.execute("INSERT INTO delivery_batches(id,job_id,state,payload,records,bytes,journal_end,created_ms) VALUES (?,?,'pending',?,?,?,?,?)",params![batch.batch_id,batch.job_id,payload,batch.records.len() as i64,payload.len() as i64,feed_end,now])?;
    if let Some(highest) = batch.records.iter().map(|record| record.revision).max() {
        feed::Origin::issued(conn, highest)?;
    }
    Ok(())
}

/// The length of `value`'s compact JSON, without keeping the bytes.
pub(super) fn serialized_len(value: &impl Serialize) -> Result<usize> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value)?;
    Ok(count.0)
}

/// What became of a record offered to a batch.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Admitted {
    /// The record is in the batch.
    Added,
    /// The batch has no room left; the record starts the next one.
    Full,
    /// The record cannot fit even an empty batch and never will: it is not
    /// sent, and the job moves past it like any other withheld record.
    Suppressed,
}

/// Ends a string field shortened to fit the batch limit. Plain ASCII with no
/// character JSON escapes, so its serialized length is its length.
const TRUNCATION_MARKER: &str = " [truncated by Agent Relay to fit the upload limit]";

/// Add `record` to `batch` unless it would take the batch over its byte
/// limit. A record that alone exceeds the limit — a tool result that printed
/// megabytes — would stop the job for good, so it is shortened to fit: one
/// content column at a time, longest first, is cut to end with
/// [`TRUNCATION_MARKER`], the batch is measured again, and a row that records
/// truncation says so. `identity` is the change's key: a column holding one of
/// its values is never cut, nor is one that describes the original row, so
/// the record keeps its identity and revision. A record whose bulk is in no
/// column it may cut is suppressed instead.
pub(super) fn push_record(
    filling: &mut Filling,
    mut record: HistoryExportRecord,
    identity: &[serde_json::Value],
    limits: &DeliveryLimits,
) -> Result<Admitted> {
    // Normalize nested JSON text before measuring the record. In particular,
    // making malformed JSON opaque can expand backslashes; the ordinary
    // oversized-record path below must see those final bytes so it can shorten
    // and mark the row instead of leaving `prepare` to fail later.
    let sanitized = crate::history::destination::sanitize_payload(&mut record.payload)?;
    if sanitized.altered_json_fields > 0 {
        eprintln!(
            "receiver payload sanitized batch_ref={} json_text_fields={}",
            hash(filling.batch.batch_id.as_bytes()),
            sanitized.altered_json_fields
        );
    }
    let mut size = filling.with(serialized_len(&record)?);
    let fill_bytes = limits
        .bootstrap_batch_bytes
        .map_or(limits.max_batch_bytes, |cap| {
            cap.min(limits.max_batch_bytes)
        });
    if size > fill_bytes && !filling.batch.records.is_empty() {
        return Ok(Admitted::Full);
    }
    while size > limits.max_batch_bytes {
        if !shorten(&mut record.payload, identity, size - limits.max_batch_bytes) {
            return Ok(Admitted::Suppressed);
        }
        size = filling.with(serialized_len(&record)?);
    }
    filling.batch.records.push(record);
    filling.bytes = size;
    Ok(Admitted::Added)
}

/// Whether a column may be cut: text that is not part of the row's identity
/// and does not describe the original row.
pub(super) fn cuttable(
    name: &str,
    value: &serde_json::Value,
    identity: &[serde_json::Value],
) -> bool {
    value.is_string()
        && !identity.contains(value)
        // `payload_json` is content; the other `payload_*` columns describe it.
        && (name == "payload_json" || !name.starts_with("payload_"))
        && !name.ends_with("_id")
        && !name.ends_with("_uid")
        && !name.ends_with("_hash")
        && name != "source"
}

/// Record on a row that has one that its uploaded text is not the stored text.
pub(super) fn mark_truncated(columns: &mut serde_json::Map<String, serde_json::Value>) {
    if let Some(flag) = columns.get_mut("payload_truncated") {
        *flag = if flag.is_boolean() {
            true.into()
        } else {
            1.into()
        };
    }
}

/// `text` cut by at least `excess` bytes and ending with the marker once, or
/// `None` when nothing is left to cut. Text not yet marked also gives up room
/// for the marker it gains, so even a small excess shortens it.
///
/// `excess` is counted in batch bytes, where the text is escaped `depth` times
/// (once as a column, twice as a string of a document in a column), so the
/// cut removes characters from the end until what they cost as carried covers
/// it: an escaped quote frees more than one byte, and no more is cut than that.
pub(super) fn cut_text(text: &str, excess: usize, depth: usize) -> Option<String> {
    let (body, gained) = match text.strip_suffix(TRUNCATION_MARKER) {
        Some(body) => (body, 0),
        None => (text, TRUNCATION_MARKER.len()),
    };
    if body.is_empty() {
        return None;
    }
    let need = excess + gained;
    let mut freed = 0;
    let mut keep = body.len();
    for (index, character) in body.char_indices().rev() {
        if freed >= need {
            break;
        }
        freed += carried_char_len(character, depth);
        keep = index;
    }
    Some(format!("{}{TRUNCATION_MARKER}", &body[..keep]))
}

/// Valid JSON `text` without the whitespace between its tokens. Strings are
/// copied as written, escapes and all, so nothing the document says changes.
pub(super) fn without_whitespace(text: &str) -> String {
    let mut compact = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for character in text.chars() {
        if in_string {
            compact.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
        } else if character == '"' {
            in_string = true;
            compact.push(character);
        } else if !matches!(character, ' ' | '\t' | '\n' | '\r') {
            compact.push(character);
        }
    }
    compact
}

/// The bytes `character` occupies once escaped as a JSON string `depth` times.
fn carried_char_len(character: char, depth: usize) -> usize {
    if character.is_ascii()
        && !character.is_ascii_control()
        && character != '"'
        && character != '\\'
    {
        return 1;
    }
    let mut text = character.to_string();
    for _ in 0..depth {
        let quoted = serde_json::Value::String(text).to_string();
        text = quoted[1..quoted.len() - 1].to_string();
    }
    text.len()
}

/// The bytes `text` occupies in a batch as a string of a JSON document that is
/// itself a column's text.
fn carried_len(text: &str) -> usize {
    let document = serde_json::Value::String(text.into()).to_string();
    serde_json::Value::String(document).to_string().len()
}

/// Cut the strings of a JSON document, longest first, until at least
/// `excess` bytes are gone or none is left to cut. Each string is visited
/// once. Returns whether anything was cut.
pub(super) fn cut_leaves(document: &mut serde_json::Value, excess: usize) -> bool {
    fn collect<'a>(value: &'a mut serde_json::Value, leaves: &mut Vec<&'a mut String>) {
        match value {
            serde_json::Value::String(text) => leaves.push(text),
            serde_json::Value::Array(items) => {
                items.iter_mut().for_each(|item| collect(item, leaves))
            }
            serde_json::Value::Object(fields) => {
                fields.values_mut().for_each(|item| collect(item, leaves))
            }
            _ => {}
        }
    }
    let mut leaves = Vec::new();
    collect(document, &mut leaves);
    // What a leaf costs, and what a cut saves, is measured as the batch
    // carries the string: escaped once inside the document and again as the
    // column's text. A short leaf of quotes can cost more than a long plain
    // one.
    let mut leaves: Vec<(usize, &mut String)> = leaves
        .into_iter()
        .map(|leaf| (carried_len(leaf), leaf))
        .collect();
    leaves.sort_by_key(|(before, _)| std::cmp::Reverse(*before));
    let marker = carried_len(TRUNCATION_MARKER);
    let mut remaining = excess;
    let mut cut = false;
    for (before, leaf) in leaves {
        if remaining == 0 || before <= marker {
            break;
        }
        let Some(shortened) = cut_text(leaf, remaining, 2) else {
            continue;
        };
        let after = carried_len(&shortened);
        if after >= before {
            continue;
        }
        remaining = remaining.saturating_sub(before - after);
        *leaf = shortened;
        cut = true;
    }
    cut
}

/// Prepare at most one bounded batch; no network operation occurs. Calls that
/// scan only excluded or unselected changes can return no batch while making
/// progress. The host repeats this call until caught up, respecting its own
/// run budget.
pub fn prepare_batch(conn: &Connection, job_id: &str, now_ms: i64) -> Result<PrepareResult> {
    let store = feed::store(conn).context(PreparationFailed)?;
    prepare_batch_with(conn, &store, job_id, now_ms, 1, Default::default(), None)
}

/// [`prepare_batch`] reading the feed through `store`, an open read-only
/// handle on `conn`'s database, so a drain opens the store once rather than
/// once per batch. An all-sources job prepares a new batch while it holds
/// fewer than `window` unresolved ones. `published` adjusts the job's limits
/// for the batch it prepares.
#[cfg(test)]
pub(crate) fn prepare_batch_from(
    conn: &Connection,
    store: &ai_hist::SessionStore,
    job_id: &str,
    now_ms: i64,
    window: usize,
    published: PublishedLimits,
) -> Result<PrepareResult> {
    prepare_batch_with(conn, store, job_id, now_ms, window, published, None)
}

/// Marks a failure to prepare a batch from local history, so one that
/// repeats is reported as such rather than as a sync that is offline. A
/// typed cause below it, such as SQLite reporting the database busy, still
/// classifies the failure first.
#[derive(Debug)]
pub struct PreparationFailed;
impl std::fmt::Display for PreparationFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("preparing an upload batch failed")
    }
}
/// Whether job `job_id` has finished its bootstrap: a session job once its
/// members are backfilled, any other job once its feed is caught up.
pub(super) fn bootstrap_complete(
    conn: &Connection,
    job: &Job,
    job_id: &str,
    scoped: bool,
) -> Result<bool> {
    if scoped {
        sessions::backfilled(conn, job_id)
    } else {
        Ok(job.caught_up)
    }
}

pub(super) fn prepare(
    conn: &Connection,
    store: &ai_hist::SessionStore,
    job_id: &str,
    now_ms: i64,
    window: usize,
    published: PublishedLimits,
    intake: hold::Intake<'_>,
) -> Result<PrepareResult> {
    let hold::Intake {
        oops_window_ms,
        scrub,
    } = intake;
    let tx = write_transaction(conn)?;
    let origin = feed::Origin::align(&tx, store)?;
    let mut job = job(&tx, job_id)?;
    ensure!(job.state == "active", "delivery job is not active");
    job.config.limits = job.config.limits.clone().with_published(published);
    let scoped = live_lane::scoped(&tx, job_id)?;
    let bootstrap_complete = bootstrap_complete(&tx, &job, job_id, scoped)?;
    if !bootstrap_complete {
        job.config.limits = job.config.limits.clone().for_bootstrap();
    }
    // A full window prepares nothing more until one of its batches resolves.
    if let Some(result) = unresolved::full_window(&tx, &job, window, scoped)? {
        tx.commit()?;
        return Ok(result);
    }
    let live_span = live_lane::Window::open(&tx, &origin, &mut job)?;
    let mut filling = Filling::new(batch_template(&tx, &job)?, scrub.clone())?;
    if scoped {
        let result = sessions::prepare(&tx, store, &origin, &job, now_ms, oops_window_ms, filling)?;
        tx.commit()?;
        return Ok(result);
    }
    let (scanned, suppressed) = filling::read_feed(
        &tx,
        store,
        &origin,
        &mut job,
        now_ms,
        oops_window_ms,
        &mut filling,
        &live_span,
    )?;
    tx.execute("UPDATE delivery_jobs SET journal_cursor=?,bootstrap_done=?,suppressed_records=suppressed_records+? WHERE id=?",params![job.cursor,job.caught_up,suppressed,job_id])?;
    let batch_id = filling::seal(&tx, job_id, &origin, filling, job.cursor, now_ms)?;
    live_span.advance(&tx, job.cursor)?;
    tx.commit()?;
    Ok(PrepareResult {
        batch_id,
        scanned_records: scanned,
        bootstrap_complete: job.caught_up,
    })
}
