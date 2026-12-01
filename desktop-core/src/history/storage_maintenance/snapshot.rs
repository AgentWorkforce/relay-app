//! Conservative existing-source producer. This is not a restore/activation API.
use super::*;
use std::time::{Duration, Instant};
mod admission;
mod copying;
mod guards;
use admission::Input;

#[derive(Debug, Args, Deserialize, Serialize)]
pub(super) struct Options {
    #[arg(long)]
    source_dir: PathBuf,
    #[arg(long)]
    reset_root: PathBuf,
    #[arg(long)]
    output_dir: PathBuf,
    #[arg(long)]
    expected_scope_sha256: String,
    /// Combined logical bytes of the two pinned databases.
    #[arg(long)]
    max_source_bytes: u64,
    /// Combined live WAL bytes, checked between backup steps.
    #[arg(long)]
    max_wal_bytes: u64,
    /// Destination free-space floor throughout copying.
    #[arg(long)]
    min_free_bytes: u64,
    /// Total backup steps across both databases.
    #[arg(long)]
    max_steps: u64,
    /// Cooperative deadline; cannot preempt a stalled SQLite/VFS operation.
    #[arg(long)]
    max_duration_ms: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    protocol: u32,
    phase: String,
    operation: String,
    qualification: String,
    scope_sha256: String,
    source_metadata: admission::Metadata,
    witness: Option<crate::history::delivery::sidecar::SnapshotWitness>,
    source_identity_sha256: String,
    source_bytes: u64,
    wal_peak_bytes: u64,
    backup_steps: u64,
    seal_sha256: Option<String>,
    refusal: Option<Refusal>,
    previous_reader: String,
    producer_provenance: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Admitted,
    BeforeSourceOpen,
    Fenced,
    Released,
    Step,
    BeforeSeal,
}

struct Budget {
    started: Instant,
    timeout: Duration,
    steps: u64,
    peak_wal: u64,
}
impl Budget {
    fn new(args: &Options) -> Result<Self> {
        let timeout = Duration::from_millis(args.max_duration_ms);
        let started = Instant::now();
        started
            .checked_add(timeout)
            .ok_or(Refusal::InvalidArguments)?;
        Ok(Self {
            started,
            timeout,
            steps: 0,
            peak_wal: 0,
        })
    }
    fn check(
        &mut self,
        args: &Options,
        input: &Input,
        guard: &guards::Lifetime,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        self.basic(cancelled)?;
        guard.check(args)?;
        input.recheck(args)?;
        let wal = input.wal_bytes(args)?;
        self.peak_wal = self.peak_wal.max(wal);
        if wal > args.max_wal_bytes {
            return Err(Refusal::WalBudget);
        }
        let parent = args.output_dir.parent().ok_or(Refusal::UnsafePath)?;
        if fs2::available_space(parent).map_err(|_| Refusal::SpaceBudget)? < args.min_free_bytes {
            return Err(Refusal::SpaceBudget);
        }
        self.basic(cancelled)
    }
    fn basic(&self, cancelled: &dyn Fn() -> bool) -> Result<()> {
        if cancelled() {
            return Err(Refusal::Cancelled);
        }
        if self.started.elapsed() >= self.timeout {
            return Err(Refusal::TimeBudget);
        }
        Ok(())
    }
    fn step(&mut self, args: &Options) -> Result<()> {
        if self.steps >= args.max_steps {
            return Err(Refusal::StepBudget);
        }
        self.steps += 1;
        Ok(())
    }
}

pub(super) fn working_path(args: &Options) -> Result<PathBuf> {
    admission::validate_output(args)
}

pub(super) fn run(args: Options, cancelled: &dyn Fn() -> bool) -> Result<Receipt> {
    run_with(args, cancelled, &mut |_| Ok(()))
}

fn run_with(
    args: Options,
    cancelled: &dyn Fn() -> bool,
    hook: &mut dyn FnMut(Stage) -> Result<()>,
) -> Result<Receipt> {
    platform_supported()?;
    let work = admission::stage_path(&args)?;
    ensure_isolated(&work)?;
    let mut budget = Budget::new(&args)?;
    // All admission is nonmutating and precedes any SQLite/lock helper open.
    let input = Input::admit(&args)?;
    hook(Stage::Admitted)?;
    let lifetime = guards::Lifetime::acquire(&args, &input)?;
    budget.check(&args, &input, &lifetime, cancelled)?;
    create_private_dir(&work)?;
    let identity_bytes =
        serde_json::to_vec(&input.expected).map_err(|_| Refusal::MetadataFailed)?;
    let mut receipt = Receipt {
        protocol: 1,
        phase: "admitted".into(),
        operation: "snapshot_copy".into(),
        qualification: "unqualified_offline_copy".into(),
        scope_sha256: args.expected_scope_sha256.clone(),
        source_metadata: input.metadata.clone(),
        witness: None,
        source_identity_sha256: digest(&identity_bytes),
        source_bytes: 0,
        wal_peak_bytes: 0,
        backup_steps: 0,
        seal_sha256: None,
        refusal: None,
        previous_reader: "not_checked".into(),
        producer_provenance: "external_immutable_binding_required".into(),
    };
    let result = copying::produce(
        &args,
        &work,
        &input,
        &lifetime,
        &mut budget,
        &mut receipt,
        cancelled,
        hook,
    )
    .and_then(|()| {
        budget.check(&args, &input, &lifetime, cancelled)?;
        // This is the final admission/budget check before publication starts.
        // Once durable publication succeeds, late flags/deadlines cannot revoke
        // that outcome. Actual publication/fsync failures still refuse through
        // PublicationUncertain/SealFailed, retaining private incomplete output.
        publish(&args, &work)
    });
    if let Err(error) = result {
        receipt.phase = "failed".into();
        receipt.refusal = Some(error);
        receipt.backup_steps = budget.steps;
        receipt.wal_peak_bytes = budget.peak_wal;
        let _ = copying::receipt(&work, &receipt);
        return Err(error);
    }
    receipt.phase = "complete".into();
    Ok(receipt)
}

fn publish(args: &Options, work: &Path) -> Result<()> {
    // Reserve the fresh final directory atomically: a concurrent existing
    // output is never overwritten by rename. Manifest remains last; the on-
    // disk receipt is prepared/unqualified until externally bound Exit0.
    create_private_dir(&args.output_dir)?;
    fs::rename(work.join("pair"), args.output_dir.join("pair")).map_err(|_| Refusal::SealFailed)?;
    copying::finish_pair(&args.output_dir.join("pair"))?;
    copying::sync_directory(work).map_err(|_| Refusal::PublicationUncertain)?;
    fs::rename(
        work.join("snapshot-receipt.json"),
        args.output_dir.join("snapshot-receipt.json"),
    )
    .map_err(|_| Refusal::SealFailed)?;
    copying::sync_directory(&args.output_dir).map_err(|_| Refusal::PublicationUncertain)?;
    copying::sync_directory(args.output_dir.parent().ok_or(Refusal::UnsafePath)?)
        .map_err(|_| Refusal::PublicationUncertain)?;
    Ok(())
}

#[cfg(test)]
mod tests;
