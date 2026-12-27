//! Upload configuration, batches and receiver outcomes.
use super::*;

/// The upload record format version.
pub const EXPORT_SCHEMA_VERSION: u32 = 1;
/// Every evidence kind a job may select: the change feed's kind names.
pub const SUPPORTED_KINDS: &[&str] = &[
    "history",
    "session_event",
    "tool_call",
    "file_edit",
    "session",
    "presence",
    "relationship",
    "commit_link",
    "source_observation",
    "observation_evidence",
    "session_marker",
];
/// Evidence kinds the probe no longer selects or drains. A job stored, or a
/// configuration sent, by an older build may still list one: it is dropped
/// on load and on receipt instead of failing the job, since the store this
/// build reads may no longer carry that kind at all.
pub const RETIRED_KINDS: &[&str] = &["trajectory"];

/// One session, as the store names it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionIdentity {
    pub source: String,
    pub session_id: String,
}

/// A nonempty explicit selection. Sources and sessions form a union. Empty
/// lists select nothing unless all_sources is true; kinds must be explicit.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExportSelection {
    pub all_sources: bool,
    pub sources: Vec<String>,
    pub sessions: Vec<SessionIdentity>,
    pub kinds: Vec<String>,
    pub excluded_sessions: Vec<SessionIdentity>,
    /// Records that name no session — a prompt logged without one — are
    /// shared. No exclusion can withhold such a record, so only a job that
    /// shares everything selects them.
    #[serde(default)]
    pub sessionless: bool,
}

/// One upload record: a revision of one stored evidence row.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryExportRecord {
    pub schema_version: u32,
    pub origin_id: String,
    pub record_id: String,
    pub revision_id: String,
    pub revision: i64,
    pub kind: String,
    pub source: String,
    pub session_id: Option<String>,
    pub operation: String,
    /// The row's stored columns under their own names, raw JSON strings
    /// kept as strings. A tombstone has a null payload and retains its
    /// logical record identity.
    pub payload: serde_json::Value,
}

/// All identifiers are non-secret application labels. Never put authentication
/// material in configuration. A new selection/mapping/account requires a new
/// generation after the old job is explicitly cancelled, not cursor reuse.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeliveryJobConfig {
    pub destination_id: String,
    pub instance_id: String,
    pub account_id: String,
    pub mapping_version: String,
    pub selection: ExportSelection,
    pub limits: DeliveryLimits,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryExportBatch {
    pub schema_version: u32,
    pub origin_id: String,
    pub batch_id: String,
    pub job_id: String,
    pub generation: i64,
    pub destination_id: String,
    pub instance_id: String,
    pub account_id: String,
    pub mapping_version: String,
    pub records: Vec<HistoryExportRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeliveryLease {
    pub job_id: String,
    pub batch_id: String,
    pub worker_id: String,
    pub fence: i64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClaimedBatch {
    pub lease: DeliveryLease,
    pub batch: HistoryExportBatch,
    pub prepared: Option<PreparedPayload>,
    /// Durable receiver progress for a partially isolated immutable batch.
    pub accepted_revision_ids: Vec<String>,
    pub suppressed_revision_ids: Vec<String>,
    /// Singleton rejections found before any accepted sibling proves that the
    /// receiver accepts this schema. These are isolation progress, not skips.
    pub rejected_revision_ids: Vec<String>,
    pub isolation_frontier: Vec<IsolationTask>,
    /// The key of an object stored for this batch, still undecided ([`StoredUpload`]).
    pub upload_key: Option<String>,
}

/// A receiver-proven conflict with the exact submitted body. Only this
/// allowlisted identity and digest data crosses the transport boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRecord {
    pub record_id: String,
    pub revision_id: String,
    pub revision: i64,
    pub submitted_digest: String,
    pub current_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRecovery {
    pub parent_batch_id: String,
    pub submitted_digest: String,
    pub quarantined: Vec<ConflictRecord>,
    pub child_batch_id: String,
}

/// Why a receiver-proven conflict could not be committed. The worker treats
/// these classes differently: an invalid plan is a truthful permanent
/// conflict, local storage trouble is retryable, and lost ownership must
/// remain a fence rather than mutate another worker's claim.
#[derive(Debug)]
pub(crate) enum ConflictRecoveryError {
    Rejected(anyhow::Error),
    Fenced,
    Storage(anyhow::Error),
}
impl std::fmt::Display for ConflictRecoveryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Rejected(_) => "delivery conflict recovery plan was rejected",
            Self::Fenced => "delivery conflict recovery lease was fenced",
            Self::Storage(_) => "delivery conflict recovery storage failed",
        })
    }
}
impl std::error::Error for ConflictRecoveryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Rejected(error) | Self::Storage(error) => Some(error.as_ref()),
            Self::Fenced => None,
        }
    }
}

/// A durable node in a destination's rejected-batch isolation search.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IsolationTask {
    pub revision_ids: Vec<String>,
    /// True when the receiver already rejected this exact subset. Such a node
    /// can be split locally before another request is needed.
    pub rejected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeliveryAcknowledgment {
    pub batch_id: String,
    /// Exact revision_ids, not bare record IDs or a remote high-water mark.
    pub accepted_revision_ids: Vec<String>,
    /// Revisions the receiver cannot handle under the current protocol. These
    /// block the job so a receiver upgrade can accept them later.
    pub unsupported_revision_ids: Vec<String>,
    /// Revisions proven, by transport isolation, to be individually rejected
    /// while sibling revisions are accepted. This is an internal adapter
    /// result and is never populated directly from a receiver receipt.
    #[serde(default)]
    pub suppressed_revision_ids: Vec<String>,
    /// Provisional singleton rejections. Core persists these so an interrupted
    /// isolation resumes, but never advances or counts them as skipped.
    #[serde(default)]
    pub rejected_revision_ids: Vec<String>,
    /// Unfinished isolation search nodes. Core persists the snapshot without
    /// interpreting it as acceptance or suppression.
    #[serde(default)]
    pub isolation_frontier: Vec<IsolationTask>,
    pub acceptance_level: AcceptanceLevel,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryFailure {
    Transient,
    RateLimited,
    AuthenticationRequired,
    PermissionDenied,
    InvalidPayload,
    ReceiverRejected,
    UnsupportedEvidence,
    MappingVersionMismatch,
    DeliveryConflict,
    /// An older managed ai-hist uploader is scheduled on this computer, so
    /// uploading here could deliver the same history twice. Retried on the
    /// transient schedule: uploads resume by themselves once it is removed.
    LegacyUploaderActive,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrepareResult {
    pub batch_id: Option<String>,
    pub scanned_records: usize,
    pub bootstrap_complete: bool,
}
