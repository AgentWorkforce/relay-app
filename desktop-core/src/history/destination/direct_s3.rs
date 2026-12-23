//! Session batches put straight into the workspace's upload inbox when
//! Control hands out upload credentials. The batch's zstd bytes become one
//! create-only object; once S3 stores it, the receiver's admission decides
//! the batch: admitted acknowledges it as queued, refused sets it aside as
//! a batch History rejects, and pending keeps the object's key on the batch
//! so a later pass (after a restart too) asks again instead of putting it
//! once more. Whenever Control declines or an answer cannot be used, the
//! send returns `None` and the batch is posted to the receiver as before.
//! Once a PUT is made, any answer but 200 or 412 leaves the batch for a
//! retry under the same key (the contract's rule).
//!
//! What Control answers (its contract): this build asks for session (`sts`)
//! credentials first, and for presigned URLs once Control answers 501
//! `unsupported_by_backend` (a store without STS; see `ask`). Control
//! answers with the kind asked for or an error, so an answer of another
//! kind is unusable and the batch is posted. A 404
//! `history_upload_direct_off` keeps the POST path and is remembered for
//! the session token that asked, for twelve to fifteen minutes or the time
//! its `Retry-After` names (see `Off`), as is a 404 showing the API root has no
//! such route (not JSON, no code, or a router's `not_found`: a site whose
//! Control predates direct uploads); a 404 naming any other code is the
//! workspace route's own and fails the send as the sync path fails a 404. A 503 or 429 posts
//! that batch only (a 429 keeps its `Retry-After`).
//!
//! Credentials, presigned URLs and the witness live in this process's
//! memory only, per receiver and for the session they were asked with
//! (its token and the stage's session generation, so a session the host
//! replaced takes them along), and are asked for again after a restart: they are never written
//! to delivery-queue.db (a job's config or its batches) or history.db, as a
//! delivery job's config holds no authentication material. Only the object
//! key, which names the object and carries no authority, is kept on a
//! batch. The session they are asked with stays in the stage's auth file.
//! Before every PUT the stage's current session must still be the one the
//! credentials were asked with, and its account the batch's. Nothing here
//! is logged but fixed causes: never a token, credential or witness.
//!
//! A site build may name storage origins its PUTs may reach on a private
//! address (`private_storage`); a PUT to one goes through storage-only
//! agents, and nothing else changes.
mod admission;
mod ask;
mod credentials;
mod private_storage;
mod sigv4;
mod storage;
#[cfg(test)]
mod storage_origins;
#[cfg(test)]
mod vectors_tests;

use super::{
    check_account, child_batch, cloud, hash,
    post::{fresh_agent, http_agent, resend_once},
    request_for_wire,
    tls::verdict,
    validate_request, wire_body, wire_request, CallBudget, ContentEncoding, DeliveryAcknowledgment,
    DeliveryFailure, HistoryExportBatch, PreparedPayload, ReceiverContext, ReceiverFailure,
    Request, Result, Stage, MAPPING_VERSION, MAX_PUBLISHED_BATCH_RECORDS,
};
use admission::decide;
use base64::Engine;
use chrono::Utc;
use credentials::Grant;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use storage::{put, unstored, Put};

/// The longest a credentials request may take of a send's budget.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest object key Control takes below the served prefix.
const MAX_RELATIVE_KEY: usize = 512;
/// The only 404 code that means direct upload is off.
const OFF: &str = "history_upload_direct_off";
/// How long Control's "off" is believed when it names no time. A workspace
/// switched to direct upload server-side is then asked again within this,
/// rather than when the session token is next replaced (about a day).
const OFF_FOR_MS: i64 = 12 * 60 * 1_000;
/// Up to this much is added to [`OFF_FOR_MS`] at random, so desktops told
/// "off" together do not all ask again at the same moment.
const OFF_JITTER_MS: u32 = 3 * 60 * 1_000;
/// The shortest an "off" answer's `Retry-After` may hold off asking again.
const OFF_AT_LEAST_MS: i64 = 60 * 1_000;

/// Where a receiver asks for upload credentials: Control's API root and the
/// workspace, and where admission is asked after (the receiver's own base
/// URL when unset). Holds no credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectUploadSource {
    pub api_url: String,
    pub workspace_id: String,
    pub admission_base_url: Option<String>,
}

/// What a receiver remembers about each source between sends: whether
/// Control said the feature is off, when it asked to wait, and the last
/// credentials it handed out; and whether the receiver has no batch route,
/// so every batch must go as an object. Process memory only, so a restart
/// asks again.
#[derive(Default)]
pub(super) struct Memory {
    sources: HashMap<(String, String), Entry>,
    /// The receiver answered a batch POST 404 while upload credentials
    /// could be asked for: a direct-only site. A batch is then never posted:
    /// a retry sends what is left of it as a new object, and a send that
    /// cannot go as an object now waits for a later pass.
    no_batch_route: bool,
}
impl Memory {
    /// The host replaced the session: no credentials asked with the old one
    /// are kept, nor what Control said about presigned URLs to it.
    pub(super) fn forget_grants(&mut self) {
        for entry in self.sources.values_mut() {
            entry.grant = None;
            entry.presigned = None;
        }
    }
    /// The receiver answered a batch POST 404: it has no batch route.
    pub(super) fn note_no_batch_route(&mut self) {
        if !std::mem::replace(&mut self.no_batch_route, true) {
            eprintln!("receiver has no batch route; sending every batch as an object");
        }
    }
}
impl std::fmt::Debug for Memory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Memory")
            .field("sources", &self.sources.len())
            .field("no_batch_route", &self.no_batch_route)
            .finish_non_exhaustive()
    }
}
#[derive(Default)]
struct Entry {
    /// Control's "off", for the session token it was said to: another
    /// token (a refreshed or new sign-in) asks again at once, and so does
    /// the same token once it lapses.
    off: Option<Off>,
    /// The epoch-ms time a busy Control asked the next request to wait for.
    not_before_ms: Option<i64>,
    /// The last credentials and the session they were asked with: another
    /// token (another user, too) or a replaced session asks again.
    grant: Option<Kept>,
    /// Control answered an `sts` ask of this session 501
    /// `unsupported_by_backend`: later asks are for presigned URLs.
    presigned: Option<PresignedOnly>,
    /// Whether the one log line for an unusable source was written.
    warned: bool,
}

/// Control's "off": the digest of the session token that heard it and the
/// epoch-ms time it lapses.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Off {
    token: String,
    until_ms: i64,
}
impl Off {
    /// "Off" heard by `token` at `now_ms`: until the time Control's
    /// `Retry-After` named (`asked`, held to at least [`OFF_AT_LEAST_MS`]),
    /// else for [`OFF_FOR_MS`] plus `jitter_ms`.
    fn heard(token: String, asked: Option<i64>, now_ms: i64, jitter_ms: i64) -> Self {
        let until_ms = match asked {
            Some(at) => at.max(now_ms.saturating_add(OFF_AT_LEAST_MS)),
            None => now_ms.saturating_add(OFF_FOR_MS).saturating_add(jitter_ms),
        };
        Self { token, until_ms }
    }
    /// Whether this "off" still stands for `token` at `now_ms`.
    fn stands(&self, token: &str, now_ms: i64) -> bool {
        self.token == token && now_ms < self.until_ms
    }
}
/// A random share of [`OFF_JITTER_MS`]; none when no randomness is at hand.
fn off_jitter_ms() -> i64 {
    let mut bytes = [0u8; 4];
    match getrandom::getrandom(&mut bytes) {
        Ok(()) => i64::from(u32::from_le_bytes(bytes) % (OFF_JITTER_MS + 1)),
        Err(_) => 0,
    }
}

/// Credentials and the session that obtained them: the digest of its
/// token and the stage's session generation then.
#[derive(Clone)]
struct Kept {
    token: String,
    epoch: u64,
    grant: Grant,
}
impl Kept {
    fn of(&self, token: &str, epoch: u64) -> bool {
        self.token == token && self.epoch == epoch
    }
}

/// A store without STS, as Control told a session (the digest of its token
/// and the stage's session generation then), and the witness seq its last
/// presigned answer carried, which the next presigned key names.
#[derive(Clone)]
struct PresignedOnly {
    token: String,
    epoch: u64,
    seq: Option<u64>,
}
impl PresignedOnly {
    fn of(&self, token: &str, epoch: u64) -> bool {
        self.token == token && self.epoch == epoch
    }
}

/// One batch as an object: its zstd bytes and what names it.
struct Upload {
    body: Vec<u8>,
    sha256: [u8; 32],
    origin_id: String,
    batch_id: String,
    account_id: String,
    revision_ids: Vec<String>,
}
impl Upload {
    /// The batch a payload carries, when it can go as an object: a body this
    /// receiver could post, without acquisition grants (only the receiver
    /// checks those), from an origin that is a valid key segment, and
    /// coded within the largest object the receiver admits, checked before
    /// any credentials are asked for. Anything else is posted, and the POST
    /// path reports what is wrong with it.
    fn of(payload: &PreparedPayload) -> Option<Self> {
        let (body, request) = Self::request(payload)?;
        Self::build(&body, request.batch)
    }
    /// What is left of the batch a payload carries once the revisions in
    /// `decided` are set apart, as an object of its own: the same child
    /// batch (its own id) the batch route would post for that remainder.
    /// `None` when nothing is left or the remainder cannot go as an object.
    fn remaining(payload: &PreparedPayload, decided: &HashSet<&str>) -> Option<Self> {
        let (_, request) = Self::request(payload)?;
        let left: Vec<_> = request
            .batch
            .records
            .iter()
            .filter(|record| !decided.contains(record.revision_id.as_str()))
            .cloned()
            .collect();
        if left.is_empty() {
            return None;
        }
        let child = child_batch(&request.batch, &left);
        let body = wire_body(
            child.clone(),
            &request.acquisition,
            MAX_PUBLISHED_BATCH_RECORDS,
        )
        .ok()?;
        Self::build(&body, child)
    }
    /// The wire body and request a payload carries, when its batch can go as
    /// an object at all.
    fn request(payload: &PreparedPayload) -> Option<(String, Request)> {
        if payload.mapping_version != MAPPING_VERSION
            || payload.content_type != "application/json"
            || payload.sha256 != hash(payload.body.as_bytes())
        {
            return None;
        }
        let (body, request) = if payload.prepared_by_this_build() {
            wire_request(payload.body.clone())
        } else {
            request_for_wire(payload)
        }
        .ok()?;
        let postable = request.protocol_version == 1 && validate_request(&request).is_ok();
        if !postable || !request.acquisition.is_empty() || !origin_valid(&request.batch.origin_id) {
            return None;
        }
        Some((body, request))
    }
    /// The object for a wire `body` carrying `batch`.
    fn build(body: &str, batch: HistoryExportBatch) -> Option<Self> {
        let body = coded(body.as_bytes())?;
        let upload = Self {
            sha256: Sha256::digest(&body).into(),
            body,
            origin_id: batch.origin_id,
            batch_id: batch.batch_id,
            account_id: batch.account_id,
            revision_ids: batch
                .records
                .into_iter()
                .map(|record| record.revision_id)
                .collect(),
        };
        relative_key_valid(&upload.key("", u64::MAX)).then_some(upload)
    }
    /// The object's key under `prefix` for a witness of `seq`.
    fn key(&self, prefix: &str, seq: u64) -> String {
        object_key(prefix, &self.origin_id, &self.batch_id, &self.sha256, seq)
    }
    /// `x-amz-checksum-sha256`: the base64 of the bytes' raw SHA-256.
    fn checksum(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(self.sha256)
    }
}

/// The key of a batch's object: the upload inbox prefix as Control served
/// it, then `o=<origin>/b=<batch>/d=<digest>-w<seq>.json.zst`, where batch
/// and digest are the first 32 hex digits of the SHA-256 of the batch id
/// and of the object bytes, and `seq` is the witness's journal seq.
fn object_key(
    prefix: &str,
    origin_id: &str,
    batch_id: &str,
    sha256: &[u8; 32],
    seq: u64,
) -> String {
    let batch = sigv4::hex(&Sha256::digest(batch_id.as_bytes()));
    let digest = sigv4::hex(sha256);
    format!(
        "{prefix}o={origin_id}/b={}/d={}-w{seq}.json.zst",
        &batch[..32],
        &digest[..32]
    )
}

/// An origin id the receiver takes (decision 0004: `[A-Za-z0-9._-]{1,128}`,
/// not starting with a dot). Control's key rule is wider, so its `o=`
/// segment always passes there too.
fn origin_valid(origin_id: &str) -> bool {
    (1..=128).contains(&origin_id.len())
        && !origin_id.starts_with('.')
        && origin_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

/// A key relative to the served prefix that Control's key rule takes: at
/// most 512 characters, each `/`-separated segment matching
/// `^[A-Za-z0-9][A-Za-z0-9._=-]{0,159}$`.
fn relative_key_valid(key: &str) -> bool {
    (1..=MAX_RELATIVE_KEY).contains(&key.len())
        && key.split('/').all(|segment| {
            (1..=160).contains(&segment.len())
                && segment
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._=-".contains(&b))
        })
}

/// Whether a PUT may go to the storage URL `url` (an `endpoint`-built or a
/// presigned one): https to any host, and plain http only to loopback
/// (`localhost` or a loopback IP literal) unless the development flag is
/// set, as a History session's bearer is sent. A URL with userinfo is
/// never put to. A local certificate override refuses the connection, as
/// it does for History.
fn allowed(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.host().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && cloud::require_secure_transport(&parsed.origin().ascii_serialization()).is_ok()
}

/// One send's view of its source.
struct Call<'a> {
    stage: Stage<'a>,
    source: &'a DirectUploadSource,
    account: &'a str,
    budget: &'a CallBudget<'a>,
    /// The digest of the stage's session token when the send began.
    token: String,
    /// The stage's session generation when the send began.
    epoch: u64,
}

/// The zstd object for a wire body, or `None` when it is larger than the
/// largest object the receiver admits. `Upload::of` checks this before a
/// credentials ask, so an oversized batch is posted without spending one.
fn coded(body: &[u8]) -> Option<Vec<u8>> {
    let body = ContentEncoding::Zstd.encode(body)?;
    u64::try_from(body.len())
        .is_ok_and(|len| len <= credentials::MAX_OBJECT_BYTES)
        .then_some(body)
}

/// What a direct send ends in; the failure is boxed, as it is large.
pub(super) type Sent<T> = std::result::Result<T, Box<ReceiverFailure>>;

/// Whether the receiver has shown it has no batch route (see [`Memory`]).
fn no_batch_route(stage: &Stage<'_>) -> bool {
    stage
        .published
        .0
        .direct
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .no_batch_route
}

/// The revisions an earlier attempt already decided: accepted, suppressed,
/// rejected, none of them sent again. Revisions on the isolation frontier
/// are still undecided.
fn decided<'a>(context: &ReceiverContext<'a>) -> HashSet<&'a str> {
    context
        .accepted_revision_ids
        .iter()
        .chain(context.suppressed_revision_ids)
        .chain(context.rejected_revision_ids)
        .map(String::as_str)
        .collect()
}

/// The direct route for a send, or `None` to post the batch. A batch whose
/// object an earlier pass stored waits on admission only: it is never put
/// or posted again. Otherwise a first send goes direct, and a retry, which
/// carries an earlier verdict, resumes on the batch route; on a receiver
/// without one (see [`Memory`]), the retry sends what is left of the batch
/// as an object instead, and a send that cannot go direct now waits for a
/// later pass rather than posting.
pub(super) fn route(
    stage: Stage<'_>,
    source: Option<&DirectUploadSource>,
    payload: &PreparedPayload,
    batch: &HistoryExportBatch,
    context: &ReceiverContext<'_>,
    budget: &CallBudget<'_>,
) -> Option<std::result::Result<DeliveryAcknowledgment, ReceiverFailure>> {
    if let Some(key) = context.upload_key {
        return Some(
            resume(stage, source, key, batch, context, budget).map_err(|failure| *failure),
        );
    }
    let source = source?;
    let first = context.accepted_revision_ids.is_empty()
        && context.suppressed_revision_ids.is_empty()
        && context.rejected_revision_ids.is_empty()
        && context.isolation_frontier.is_empty();
    let direct_only = no_batch_route(&stage);
    let upload = if first {
        Upload::of(payload)
    } else if direct_only {
        // Nothing left (the batch route then settles the verdict without a
        // request) is `None`, as is a remainder that cannot be an object.
        Upload::remaining(payload, &decided(context))
    } else {
        None
    };
    // A batch that cannot go as an object is posted, and fails as it would
    // have.
    let upload = upload?;
    match send(stage, source, budget, upload) {
        Ok(Some(ack)) if first => Some(Ok(ack)),
        Ok(Some(ack)) => Some(Ok(merged(ack, batch, context))),
        Err(failure) => Some(Err(*failure)),
        // Control declined for now, or the session or credentials could
        // not be used: with no batch route to fall back on, a later pass
        // asks again.
        Ok(None) if direct_only => Some(Err(DeliveryFailure::Transient.into())),
        Ok(None) => None,
    }
}

/// A queued acknowledgment for the remainder of a batch, merged with what
/// earlier attempts decided, as the batch route merges a retry's receipt:
/// the earlier accepted revisions stay accepted, and once any revision is
/// accepted, the earlier provisional rejections are suppressed.
fn merged(
    remainder: DeliveryAcknowledgment,
    batch: &HistoryExportBatch,
    context: &ReceiverContext<'_>,
) -> DeliveryAcknowledgment {
    let mut accepted = context.accepted_revision_ids.to_vec();
    accepted.extend(remainder.accepted_revision_ids);
    let mut suppressed = context.suppressed_revision_ids.to_vec();
    let rejected = if accepted.is_empty() {
        context.rejected_revision_ids.to_vec()
    } else {
        suppressed.extend_from_slice(context.rejected_revision_ids);
        vec![]
    };
    DeliveryAcknowledgment {
        batch_id: batch.batch_id.clone(),
        accepted_revision_ids: accepted,
        unsupported_revision_ids: vec![],
        suppressed_revision_ids: suppressed,
        rejected_revision_ids: rejected,
        isolation_frontier: vec![],
        acceptance_level: remainder.acceptance_level,
    }
}

/// Put `upload` (the batch, or what is left of it) into the upload inbox.
/// `Some` acknowledgment when S3 stored it and the pipeline took it; `None`
/// to post it instead; a failure the POST path would also have failed with,
/// or, once the object is stored, one that keeps its key on the batch
/// (pending) or sets the batch aside (refused).
fn send(
    stage: Stage<'_>,
    source: &DirectUploadSource,
    budget: &CallBudget<'_>,
    upload: Upload,
) -> Sent<Option<DeliveryAcknowledgment>> {
    let epoch = stage.epoch();
    let Ok(session) = stage.session() else {
        return Ok(None);
    };
    let call = Call {
        token: hash(session.access_token.as_bytes()),
        epoch,
        stage,
        source,
        account: &upload.account_id,
        budget,
    };
    if !call.usable() {
        return Ok(None);
    }
    let Some(key) = call
        .store(&upload)
        .map_err(|error| Box::new(verdict(&error)))?
    else {
        return Ok(None);
    };
    decide(&call, &key, &upload.batch_id, &upload.revision_ids).map(Some)
}

/// Ask again about the object an earlier send stored for `batch` under
/// `key`: nothing is put and no credentials are asked for. Admission is
/// asked where the source names, else at the receiver's own base URL. An
/// object holding only what was left of the batch after an earlier verdict
/// is acknowledged with that verdict merged in.
fn resume(
    stage: Stage<'_>,
    source: Option<&DirectUploadSource>,
    key: &str,
    batch: &HistoryExportBatch,
    context: &ReceiverContext<'_>,
    budget: &CallBudget<'_>,
) -> Sent<DeliveryAcknowledgment> {
    let receiver_only = DirectUploadSource {
        api_url: String::new(),
        workspace_id: String::new(),
        admission_base_url: None,
    };
    let epoch = stage.epoch();
    let session = stage.session().map_err(|error| Box::new(verdict(&error)))?;
    let call = Call {
        token: hash(session.access_token.as_bytes()),
        epoch,
        stage,
        source: source.unwrap_or(&receiver_only),
        account: &batch.account_id,
        budget,
    };
    let decided = decided(context);
    let revisions: Vec<String> = batch
        .records
        .iter()
        .filter(|record| !decided.contains(record.revision_id.as_str()))
        .map(|record| record.revision_id.clone())
        .collect();
    let ack = decide(&call, key, &batch.batch_id, &revisions)?;
    Ok(if decided.is_empty() {
        ack
    } else {
        merged(ack, batch, context)
    })
}

impl Call<'_> {
    fn remember<T>(&self, change: impl FnOnce(&mut Entry) -> T) -> T {
        let mut memory = self
            .stage
            .published
            .0
            .direct
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let source = (
            self.source.api_url.clone(),
            self.source.workspace_id.clone(),
        );
        change(memory.sources.entry(source).or_default())
    }
    /// Log, once per source, why a batch is posted instead.
    fn note(&self, cause: &str) {
        if !self.remember(|entry| std::mem::replace(&mut entry.warned, true)) {
            eprintln!("direct upload unavailable; posting batches instead cause={cause}");
        }
    }
    /// Whether to ask at all: not while Control's "off" stands for this
    /// session token (it lapses after a while, see [`Off`]), nor while it
    /// asked to wait. Another token, or a session the host replaced, drops
    /// what was kept for the last one.
    fn usable(&self) -> bool {
        let now = Utc::now().timestamp_millis();
        self.remember(|entry| {
            if entry
                .off
                .as_ref()
                .is_some_and(|off| !off.stands(&self.token, now))
            {
                entry.off = None;
            }
            if entry
                .grant
                .as_ref()
                .is_some_and(|kept| !kept.of(&self.token, self.epoch))
            {
                entry.grant = None;
            }
            if entry
                .presigned
                .as_ref()
                .is_some_and(|only| !only.of(&self.token, self.epoch))
            {
                entry.presigned = None;
            }
            entry.off.is_none() && !entry.not_before_ms.is_some_and(|at| at > now)
        })
    }
    /// Store the object, renewing the credentials once when S3 says they
    /// expired or the session changed under them: its key, `None` to post
    /// the batch, or an error that keeps it for a retry. Every PUT, kept
    /// credentials' included, first checks the session as a POST would.
    fn store(&self, upload: &Upload) -> Result<Option<String>> {
        for renew in [false, true] {
            let Some(kept) = self.grant(upload, renew)? else {
                return Ok(None);
            };
            if !self.bound(&kept)? {
                self.remember(|entry| {
                    if entry
                        .grant
                        .as_ref()
                        .is_some_and(|held| held.of(&kept.token, kept.epoch))
                    {
                        entry.grant = None;
                    }
                });
                if renew {
                    return Ok(None);
                }
                continue;
            }
            let grant = kept.grant;
            if u64::try_from(upload.body.len()).map_or(true, |len| len > grant.max_object_bytes) {
                return Ok(None);
            }
            let key = upload.key(&grant.key_prefix, grant.witness_seq);
            match put(self, &grant, upload, &key)? {
                Put::Stored => return Ok(Some(key)),
                Put::Unsent => return Ok(None),
                Put::Expired => {}
            }
        }
        Err(unstored(403, None))
    }
    /// Whether `kept` may put now: the stage's current session must be the
    /// batch account's, as a POST checks, and the one the credentials were
    /// asked with (the same token and session generation).
    fn bound(&self, kept: &Kept) -> Result<bool> {
        let session = self.stage.session()?;
        check_account(&session, self.account)?;
        let token = hash(session.access_token.as_bytes());
        Ok(kept.of(&token, self.stage.epoch()) && kept.epoch == self.epoch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_793_000_000_000;

    #[test]
    fn off_lapses_after_its_time_and_never_stands_for_another_token() {
        let off = Off::heard("t1".into(), None, NOW, 0);
        assert!(off.stands("t1", NOW));
        assert!(
            off.stands("t1", NOW + OFF_FOR_MS - 1),
            "not asked again before it lapses"
        );
        assert!(
            !off.stands("t1", NOW + OFF_FOR_MS),
            "asked again once it lapses"
        );
        assert!(
            !off.stands("t2", NOW),
            "a replaced token asks again at once"
        );
    }

    #[test]
    fn off_without_a_time_lasts_twelve_to_fifteen_minutes() {
        for _ in 0..64 {
            let until = Off::heard("t".into(), None, NOW, off_jitter_ms()).until_ms;
            assert!(
                (NOW + OFF_FOR_MS..=NOW + OFF_FOR_MS + i64::from(OFF_JITTER_MS)).contains(&until)
            );
        }
    }

    #[test]
    fn off_keeps_the_time_retry_after_names_but_at_least_a_minute() {
        assert_eq!(
            Off::heard("t".into(), Some(NOW + 300_000), NOW, 99).until_ms,
            NOW + 300_000
        );
        assert_eq!(
            Off::heard("t".into(), Some(NOW + 5_000), NOW, 99).until_ms,
            NOW + OFF_AT_LEAST_MS
        );
    }

    #[test]
    fn an_object_over_the_receiver_ceiling_is_never_coded_for_upload() {
        // Hex of hash-chained bytes halves under zstd: about 2.6 MiB of
        // object from 5.2 MiB of text, over the ceiling.
        let mut block = [0u8; 32];
        let mut text = |blocks: usize| -> Vec<u8> {
            (0..blocks)
                .flat_map(|_| {
                    block = Sha256::digest(block).into();
                    sigv4::hex(&block).into_bytes()
                })
                .collect()
        };
        let large = text(85_000);
        let object = ContentEncoding::Zstd.encode(&large).unwrap();
        assert!(u64::try_from(object.len()).unwrap() > credentials::MAX_OBJECT_BYTES);
        assert!(coded(&large).is_none());
        let small = text(1_024);
        let object = coded(&small).unwrap();
        assert_eq!(zstd::bulk::decompress(&object, small.len()).unwrap(), small);
    }

    #[test]
    fn an_object_key_is_the_served_prefix_then_origin_batch_digest_and_seq() {
        let sha256: [u8; 32] = Sha256::digest(b"zstd frame").into();
        let key = object_key(
            "fixture-inbox/ws=ws-fixture/u=u1/",
            "origin-1",
            "batch-1",
            &sha256,
            7,
        );
        let batch = sigv4::hex(&Sha256::digest(b"batch-1"));
        let digest = sigv4::hex(&sha256);
        assert_eq!(
            key,
            format!(
                "fixture-inbox/ws=ws-fixture/u=u1/o=origin-1/b={}/d={}-w7.json.zst",
                &batch[..32],
                &digest[..32]
            )
        );
        // The longest key under the prefix meets Control's key rule.
        let origin = "o".repeat(128);
        assert!(relative_key_valid(&object_key(
            "",
            &origin,
            "batch-1",
            &sha256,
            u64::MAX
        )));
    }

    #[test]
    fn an_origin_is_checked_by_the_receiver_rule() {
        assert!(origin_valid("origin_1.a-b"));
        assert!(origin_valid(&"a".repeat(128)));
        for origin in [
            "",
            ".hidden",
            "a:b",
            "a=b",
            "a/b",
            "a b",
            "é",
            &"a".repeat(129),
        ] {
            assert!(!origin_valid(origin), "{origin:?}");
        }
    }

    #[test]
    fn a_relative_key_is_bounded_by_length_and_segment_rule() {
        let segment = format!("a{}", "b".repeat(159));
        let long = [segment.as_str(); 3].join("/");
        let longest = format!("{long}/{}", "c".repeat(29));
        assert_eq!(longest.len(), 512);
        assert!(relative_key_valid(&longest));
        assert!(!relative_key_valid(&format!("{longest}c")));
        assert!(relative_key_valid("o=a.b/b=1/d=2-w3.json.zst"));
        assert!(!relative_key_valid(&format!("a{}", "b".repeat(160))));
        for key in ["", "/a", "a//b", "a/", ".a", "-a", "a b", "a/é", "o=a:b"] {
            assert!(!relative_key_valid(key), "{key:?}");
        }
    }

    #[test]
    fn storage_is_https_on_any_host_or_http_on_loopback() {
        assert!(allowed("http://127.0.0.1:9000/bucket/key"));
        assert!(allowed("http://[::1]:9000"));
        assert!(allowed("http://localhost:9000"));
        assert!(allowed(
            "https://objects.example.test:9000/relayhistory/b/k?X-Amz-Signature=s"
        ));
        assert!(allowed("https://10.0.0.5:9000"));
        assert!(!allowed("http://10.0.0.5:9000"));
        assert!(!allowed("http://storage.example.com"));
        assert!(!allowed("http://127.0.0.1.example.com"));
        assert!(!allowed("https://user:pass@objects.example.test"));
        assert!(!allowed("ftp://objects.example.test"));
        assert!(!allowed("not a url"));
    }
}
