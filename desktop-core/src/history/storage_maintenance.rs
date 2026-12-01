//! Offline-copy qualification only. No install discovery, capture or transport.
//!
//! Seals bind bytes, not restore or upload authority. Snapshot production is
//! conservative maintenance, not a forensic zero-write or activation command.

use clap::{Args, Parser, Subcommand};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const SEAL: &str = "offline-pair.json";
const HISTORY: &str = "history.db";
const QUEUE: &str = "delivery-queue.db";
const STATE: &str = "offline-qa.json";
const MAX_SEAL: u64 = 16 * 1024;
mod snapshot;
mod transport;

#[derive(Parser)]
#[command(
    name = "storage",
    about = "Produce explicit maintenance copies, or inspect/migrate sealed offline copies"
)]
struct Command {
    #[arg(long, global = true, hide = true)]
    offline_isolated: bool,
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Subcommand)]
enum Operation {
    /// Validate current-reader compatibility on a disposable copy; never migrate.
    InspectCopy(CopyArgs),
    /// Run the collector's schema owner-open on a disposable copy only.
    MigrateCopy(CopyArgs),
    /// Conservative maintenance snapshot from an explicitly scoped existing pair.
    SnapshotCopy(snapshot::Options),
}

#[derive(Debug, Args, Deserialize, Serialize)]
struct CopyArgs {
    #[arg(long)]
    snapshot_dir: PathBuf,
    #[arg(long)]
    work_dir: PathBuf,
    #[arg(long)]
    expected_seal_sha256: String,
    #[arg(long)]
    max_total_bytes: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct FileSeal {
    bytes: u64,
    sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Seal {
    protocol: u32,
    purpose: String,
    state: String,
    // A future common-cut producer needs a separately reviewed protocol. A
    // hand-written assertion cannot promote this QA envelope to that proof.
    provenance: String,
    history: FileSeal,
    delivery_queue: FileSeal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Refusal {
    InvalidArguments,
    UnsupportedPlatform,
    UnsafePath,
    UnsafeSource,
    InvalidSeal,
    SealMismatch,
    ByteLimit,
    WorkExists,
    CopyFailed,
    OwnerOpenFailed,
    ReaderOpenFailed,
    SourceChanged,
    ReceiptFailed,
    IsolationRequired,
    ChildFailed,
    LockBusy,
    MetadataFailed,
    ScopeMismatch,
    SourcePending,
    WitnessMismatch,
    SourceOpenFailed,
    LifecycleChanged,
    StepBudget,
    TimeBudget,
    WalBudget,
    SpaceBudget,
    Cancelled,
    SealFailed,
    PublicationUncertain,
}
type Result<T> = std::result::Result<T, Refusal>;

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Refusal {}

#[derive(Debug, Deserialize, Serialize)]
struct Counts {
    sessions: u64,
    events: u64,
    delivery_jobs: u64,
    delivery_batches: u64,
    delivery_exclusions: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    protocol: u32,
    phase: String,
    operation: String,
    seal_sha256: String,
    common_cut: String,
    previous_reader: String,
    counts: Option<Counts>,
    refusal: Option<Refusal>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum Output {
    Copy(Receipt),
    Snapshot(snapshot::Receipt),
}

fn execute_output(operation: Operation) -> Result<Output> {
    match operation {
        Operation::SnapshotCopy(args) => {
            let signals = transport::Signals::new()?;
            snapshot::run(args, &|| signals.cancelled()).map(Output::Snapshot)
        }
        copy => execute(copy).map(Output::Copy),
    }
}

/// Called before the normal CLI's profile/account/plugin startup. Errors are
/// codes only: SQLite errors and user arguments can contain private contents.
pub fn dispatch(arguments: &[String]) -> Option<i32> {
    if arguments.first().map(String::as_str) != Some("storage") {
        return None;
    }
    let command = match Command::try_parse_from(arguments) {
        Ok(command) => command,
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            print!("{error}");
            return Some(0);
        }
        Err(_) => {
            println!("{{\"protocol\":1,\"phase\":\"refused\",\"refusal\":\"invalid_arguments\"}}");
            return Some(2);
        }
    };
    let result = if command.offline_isolated {
        execute_output(command.operation)
    } else {
        isolated(arguments, command.operation)
    };
    match result {
        Ok(receipt) => match serde_json::to_string(&receipt) {
            Ok(json) => {
                println!("{json}");
                Some(0)
            }
            Err(_) => {
                println!("{{\"protocol\":1,\"phase\":\"refused\",\"refusal\":\"receipt_failed\"}}");
                Some(1)
            }
        },
        Err(refusal) => {
            println!(
                "{}",
                serde_json::json!({"protocol":1,"phase":"refused","refusal":refusal})
            );
            Some(1)
        }
    }
}

fn operation_work(operation: &Operation) -> Result<PathBuf> {
    match operation {
        Operation::InspectCopy(args) | Operation::MigrateCopy(args) => {
            validate_work_path(args)?;
            Ok(args.work_dir.clone())
        }
        Operation::SnapshotCopy(args) => snapshot::working_path(args),
    }
}

// Both owner-open and its nested feed::store use the SDK's default root
// resolver. Isolate the entire process, rather than temporarily changing the
// multi-threaded app's environment or forking its migration implementation.
fn isolation_environment(
    work: &Path,
) -> std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString> {
    let environment = [
        ("HOME", work.to_path_buf()),
        ("USERPROFILE", work.to_path_buf()),
        ("TMPDIR", work.to_path_buf()),
        ("XDG_DATA_HOME", work.join("xdg-data")),
        ("XDG_CONFIG_HOME", work.join("xdg-config")),
        ("XDG_CACHE_HOME", work.join("xdg-cache")),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value.into_os_string()))
    .collect();
    macos_runtime_environment(environment)
}

#[cfg(target_os = "macos")]
fn macos_runtime_environment(
    mut environment: std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString> {
    // CoreFoundation otherwise adds this during process initialization. Supply
    // the nonsecret EUID/default encoding explicitly; never inherit its value.
    environment.insert(
        "__CF_USER_TEXT_ENCODING".into(),
        format!("0x{:X}:0x0:0x0", nix::unistd::geteuid().as_raw()).into(),
    );
    environment
}
#[cfg(not(target_os = "macos"))]
fn macos_runtime_environment(
    environment: std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString>,
) -> std::collections::BTreeMap<std::ffi::OsString, std::ffi::OsString> {
    environment
}

fn configure_isolation(command: &mut std::process::Command, work: &Path) -> Result<()> {
    let parent = work.parent().ok_or(Refusal::UnsafePath)?;
    command.env_clear().envs(isolation_environment(work));
    command.current_dir(parent);
    command.stdin(std::process::Stdio::null());
    Ok(())
}

fn isolated(arguments: &[String], operation: Operation) -> Result<Output> {
    platform_supported()?;
    let work = operation_work(&operation)?;
    let executable = std::env::current_exe().map_err(|_| Refusal::IsolationRequired)?;
    let mut command = std::process::Command::new(executable);
    command.args(arguments).arg("--offline-isolated");
    configure_isolation(&mut command, &work)?;
    let output = if matches!(operation, Operation::SnapshotCopy(_)) {
        transport::wait(command)?
    } else {
        command.output().map_err(|_| Refusal::IsolationRequired)?
    };
    child_receipt(output)
}

fn child_receipt(output: std::process::Output) -> Result<Output> {
    // Preserve the qualified parent refusal semantics for both copy variants:
    // no raw SDK stdout/stderr or private path is forwarded on child failure.
    if output.status.success() {
        serde_json::from_slice(&output.stdout).map_err(|_| Refusal::ReceiptFailed)
    } else {
        let value: serde_json::Value =
            serde_json::from_slice(&output.stdout).map_err(|_| Refusal::ChildFailed)?;
        Err(
            serde_json::from_value(value.get("refusal").cloned().ok_or(Refusal::ChildFailed)?)
                .map_err(|_| Refusal::ChildFailed)?,
        )
    }
}

fn execute(operation: Operation) -> Result<Receipt> {
    platform_supported()?;
    let (args, migrate) = match operation {
        Operation::InspectCopy(args) => (args, false),
        Operation::MigrateCopy(args) => (args, true),
        Operation::SnapshotCopy(_) => return Err(Refusal::InvalidArguments),
    };
    ensure_isolated(&args.work_dir)?;
    execute_copy(args, migrate)
}

fn ensure_isolated(work: &Path) -> Result<()> {
    if std::env::vars_os().collect::<std::collections::BTreeMap<_, _>>()
        != isolation_environment(work)
    {
        return Err(Refusal::IsolationRequired);
    }
    Ok(())
}

fn execute_copy(args: CopyArgs, migrate: bool) -> Result<Receipt> {
    let seal = validate(&args)?;
    validate_work_path(&args)?;
    create_private_dir(&args.work_dir)?;
    let mut receipt = Receipt {
        protocol: 1,
        phase: "copying".into(),
        operation: if migrate {
            "migrate_copy"
        } else {
            "inspect_copy"
        }
        .into(),
        seal_sha256: args.expected_seal_sha256.clone(),
        common_cut: "unqualified".into(),
        previous_reader: "not_checked".into(),
        counts: None,
        refusal: None,
    };
    // Never clean/reuse a failed workspace: partial artifacts remain explicit.
    let result = perform(&args, &seal, migrate, &mut receipt);
    if let Err(error) = result {
        receipt.phase = "failed".into();
        receipt.refusal = Some(error);
        let _ = write_receipt(&args.work_dir, &receipt);
        return Err(error);
    }
    receipt.phase = "complete".into();
    write_receipt(&args.work_dir, &receipt)?;
    Ok(receipt)
}

fn perform(args: &CopyArgs, seal: &Seal, migrate: bool, receipt: &mut Receipt) -> Result<()> {
    write_receipt(&args.work_dir, receipt)?;
    for (name, expected) in [(HISTORY, &seal.history), (QUEUE, &seal.delivery_queue)] {
        copy_file(
            &args.snapshot_dir.join(name),
            &args.work_dir.join(name),
            expected,
        )?;
    }
    validate_unchanged(args, seal)?;
    // The workspace is newly created, private, and is never an install.
    // Still take the owner's collector lock before invoking its real open.
    let lock = private_file(&args.work_dir.join("collector.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(|_| Refusal::UnsafePath)?;
    if migrate {
        receipt.phase = "owner_open".into();
        write_receipt(&args.work_dir, receipt)?;
        let db = super::delivery::open_db(&args.work_dir.join(HISTORY))
            .map_err(|_| Refusal::OwnerOpenFailed)?;
        drop(db);
    }
    receipt.phase = "reader_check".into();
    write_receipt(&args.work_dir, receipt)?;
    receipt.counts = Some(inspect(&args.work_dir)?);
    validate_unchanged(args, seal)?;
    // close all SQLite handles before publishing completion.
    drop(lock);
    Ok(())
}

fn inspect(directory: &Path) -> Result<Counts> {
    let mut options = ai_hist::StoreOptions::default();
    options.db_path = Some(directory.join(HISTORY));
    options.read_only = true;
    let _store = ai_hist::SessionStore::open(options).map_err(|_| Refusal::ReaderOpenFailed)?;
    // Checks the production ready/done manifest equality; no fallback or repair.
    let queue = super::delivery::open_db_readonly(&directory.join(HISTORY))
        .map_err(|_| Refusal::ReaderOpenFailed)?;
    let history = rusqlite::Connection::open_with_flags(
        directory.join(HISTORY),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|_| Refusal::ReaderOpenFailed)?;
    let count = |db: &rusqlite::Connection, sql| {
        db.query_row(sql, [], |row| row.get(0))
            .map_err(|_| Refusal::ReaderOpenFailed)
    };
    Ok(Counts {
        sessions: count(&history, "SELECT COUNT(*) FROM sessions")?,
        events: count(&history, "SELECT COUNT(*) FROM session_events")?,
        delivery_jobs: count(&queue, "SELECT COUNT(*) FROM delivery_jobs")?,
        delivery_batches: count(&queue, "SELECT COUNT(*) FROM delivery_batches")?,
        delivery_exclusions: count(&queue, "SELECT COUNT(*) FROM delivery_exclusions")?,
    })
}

mod files;
use files::*;

#[cfg(test)]
mod tests;
