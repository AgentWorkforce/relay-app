//! Stored destination bodies and partial reads for consent and settlement.
use super::*;

/// The build identity [`PreparedPayload::prepared_by`] records: the probe's
/// version and the Git revision it was built from.
pub static THIS_BUILD: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "{}@{}",
        agent_relay_node::VERSION,
        agent_relay_node::BUILD_REVISION
    )
});

/// Destination body only, without authorization headers or credentials.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PreparedPayload {
    pub mapping_version: String,
    pub content_type: String,
    pub body: String,
    pub sha256: String,
    /// The build whose receiver produced `body` with [`Receiver::prepare`]:
    /// the worker records it when it stores that body. A receiver that sees
    /// its own build here, with `sha256` matching `body`, holds exactly the
    /// bytes its own `prepare` returned. None for a body stored otherwise.
    ///
    /// [`Receiver::prepare`]: worker::Receiver::prepare
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepared_by: Option<String>,
}
impl PreparedPayload {
    /// The destination body as it is retained: a JSON envelope whose escaping
    /// of the body can far exceed the body's own length.
    pub fn stored(
        mapping_version: &str,
        content_type: &str,
        body: &str,
        prepared_by: Option<&str>,
    ) -> Self {
        Self {
            mapping_version: mapping_version.into(),
            content_type: content_type.into(),
            body: body.into(),
            sha256: hash(body),
            prepared_by: prepared_by.map(str::to_owned),
        }
    }
    /// Whether this build's receiver produced `body`. It holds those exact
    /// bytes only while `sha256` matches `body`, which the caller checks.
    pub fn prepared_by_this_build(&self) -> bool {
        self.prepared_by.as_deref() == Some(THIS_BUILD.as_str())
    }
    /// The exact bytes the batch row holds for this payload, which is what
    /// `max_prepared_bytes` bounds.
    pub fn retained_bytes(&self) -> Result<usize> {
        serialized_len(self)
    }
}
/// A payload with the exact text its batch row retains, hashed and serialized
/// once, before the journal's write lock is taken: a pipelined drain builds it
/// on a sender thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RetainedPayload {
    pub(super) payload: PreparedPayload,
    pub(super) text: String,
}
impl RetainedPayload {
    pub fn new(payload: PreparedPayload) -> Result<Self> {
        let text = serde_json::to_string(&payload)?;
        Ok(Self { payload, text })
    }
    /// [`PreparedPayload::retained_bytes`], which `max_prepared_bytes` bounds.
    pub(crate) fn len(&self) -> usize {
        self.text.len()
    }
}

/// Persist exact destination wire bytes before sending. An adapter upgrade must
/// handle this stored mapping_version/body, or block the job. Calling again with
/// different bytes is rejected; rotating auth headers are deliberately separate.
/// The payload records no preparing build: see [`PreparedPayload::prepared_by`].
pub fn store_prepared_payload(
    conn: &Connection,
    lease: &DeliveryLease,
    mapping_version: &str,
    content_type: &str,
    body: &str,
    clock: &dyn Fn() -> i64,
) -> Result<PreparedPayload> {
    store_payload(
        conn,
        lease,
        RetainedPayload::new(PreparedPayload::stored(
            mapping_version,
            content_type,
            body,
            None,
        ))?,
        clock,
    )
}

/// [`store_prepared_payload`] for a payload already hashed and serialized:
/// the worker's, for a body this build's receiver returned from `prepare`.
pub(crate) fn store_payload(
    conn: &Connection,
    lease: &DeliveryLease,
    retained: RetainedPayload,
    clock: &dyn Fn() -> i64,
) -> Result<PreparedPayload> {
    let RetainedPayload {
        payload,
        text: retained,
    } = retained;
    let content_type = &payload.content_type;
    ensure!(
        !content_type.is_empty()
            && content_type.len() <= 200
            && !content_type.contains(['\r', '\n']),
        "invalid content type"
    );
    let tx = write_transaction(conn)?;
    let now_ms = clock();
    check_lease(&tx, lease, now_ms, LeaseCheck::Live)?;
    let job = job(&tx, &lease.job_id)?;
    ensure!(
        payload.mapping_version == job.config.mapping_version,
        "destination mapping version mismatch"
    );
    ensure!(
        retained.len() <= job.config.limits.max_prepared_bytes,
        "prepared delivery payload too large"
    );
    let (batch, stored) = pending_scope(&tx, lease)?.context("delivery batch missing")?;
    ensure!(
        Consent::new(&tx, &job.id, &job.config.selection)?.admits_all(&batch.records)?,
        "delivery batch is now excluded"
    );
    if let Some(stored) = stored {
        // The same bytes are the same payload; anything else is compared
        // as a payload, so a body persisted by another build is not refused
        // for how it was encoded or which build recorded it.
        if stored != retained {
            let stored: PreparedPayload = serde_json::from_str(&stored)?;
            ensure!(
                stored.mapping_version == payload.mapping_version
                    && stored.content_type == payload.content_type
                    && stored.body == payload.body
                    && stored.sha256 == payload.sha256,
                "cannot replace persisted destination payload"
            );
            return Ok(stored);
        }
        return Ok(payload);
    }
    tx.execute(
        "UPDATE delivery_batches SET prepared=? WHERE id=?",
        params![retained, lease.batch_id],
    )?;
    tx.commit()?;
    Ok(payload)
}

/// Recheck immediately before dispatch, after async mapping or lease renewal.
/// Returns only the exact persisted body. Local fencing cannot retract a socket
/// request already sent; destinations still need idempotency/revision ordering.
pub fn validate_dispatch(
    conn: &Connection,
    lease: &DeliveryLease,
    clock: &dyn Fn() -> i64,
) -> Result<PreparedPayload> {
    let tx = write_transaction(conn)?;
    // Dated from inside the lock: a wait for it longer than the lease must
    // not validate against a timestamp from before the wait.
    let now_ms = clock();
    check_lease(&tx, lease, now_ms, LeaseCheck::Live)?;
    let job = job(&tx, &lease.job_id)?;
    let (batch, prepared) = pending_scope(&tx, lease)?.context("delivery batch missing")?;
    ensure!(
        Consent::new(&tx, &job.id, &job.config.selection)?.admits_all(&batch.records)?,
        "delivery batch is now excluded"
    );
    let prepared = prepared.context("destination payload must be persisted before dispatch")?;
    Ok(serde_json::from_str(&prepared)?)
}

/// What consent reads of one record: its kind, source and session, and for a
/// relationship the child session it discloses.
pub(super) struct RecordScope<'a> {
    pub(super) kind: &'a str,
    pub(super) source: &'a str,
    pub(super) session_id: Option<&'a str>,
    pub(super) child_session_id: Option<&'a str>,
}
impl<'a> RecordScope<'a> {
    pub(super) fn of(record: &'a HistoryExportRecord) -> Self {
        Self {
            kind: &record.kind,
            source: &record.source,
            session_id: record.session_id.as_deref(),
            child_session_id: record
                .payload
                .get("child_session_id")
                .and_then(|v| v.as_str()),
        }
    }
}

/// The parts of a stored batch record that consent and acknowledgment read.
/// A batch row holds up to the batch byte cap of JSON and is read on every
/// attempt, so its payloads are skipped rather than materialized: only a
/// relationship's `child_session_id` is kept.
#[derive(Deserialize)]
pub(super) struct StoredRecord {
    pub(super) revision_id: String,
    kind: String,
    source: String,
    session_id: Option<String>,
    #[serde(default, deserialize_with = "child_session")]
    payload: Option<String>,
}
impl StoredRecord {
    pub(super) fn scope(&self) -> RecordScope<'_> {
        RecordScope {
            kind: &self.kind,
            source: &self.source,
            session_id: self.session_id.as_deref(),
            child_session_id: self.payload.as_deref(),
        }
    }
}
#[derive(Deserialize)]
pub(super) struct StoredBatch {
    pub(super) records: Vec<StoredRecord>,
}

/// A payload's `child_session_id` when the payload is an object holding a
/// string there, read the way `serde_json::Value::get` would (the last of
/// repeated keys wins); everything else in the payload is skipped.
fn child_session<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
    struct Child;
    impl<'de> Visitor<'de> for Child {
        type Value = Option<String>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a record payload")
        }
        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut child = None;
            while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                if key == "child_session_id" {
                    child = map
                        .next_value::<serde_json::Value>()?
                        .as_str()
                        .map(str::to_owned);
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(child)
        }
        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_none<E>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_bool<E>(self, _: bool) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E>(self, _: i64) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E>(self, _: u64) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E>(self, _: f64) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_str<E>(self, _: &str) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
    }
    deserializer.deserialize_any(Child)
}

/// The leased batch as consent and acknowledgment read it, and its retained
/// destination body as stored.
pub(super) fn pending_scope(
    conn: &Connection,
    lease: &DeliveryLease,
) -> Result<Option<(StoredBatch, Option<String>)>> {
    let value = conn.query_row("SELECT payload,prepared FROM delivery_batches WHERE id=? AND job_id=? AND state IN ('pending','leased','retry_wait','blocked')",params![lease.batch_id,lease.job_id],|row| Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?))).optional()?;
    value
        .map(|(payload, prepared)| Ok((serde_json::from_str(&payload)?, prepared)))
        .transpose()
}
