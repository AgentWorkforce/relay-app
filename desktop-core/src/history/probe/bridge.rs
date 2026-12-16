//! Desktop bridge v1. Credentials stay in the probe; only safe status is emitted.
//! Sharing changes stop the collector and persist a replayable plan before
//! replacing a delivery generation. An interrupted change fences startup until
//! recovery completes, so it cannot accidentally broaden sharing.
pub(super) mod openclaw_upgrade;
mod selection_validation;
mod sharing_plan;
use sharing_plan::make_plan;
mod sharing_entry;
use sharing_entry::{newer_sharing_entry, sharing_entry};
#[cfg(test)]
mod consent_tests;
mod session_rows;
mod cloud_selection_error;
use cloud_selection_error::{cloud_selection_error, earlier_change_error};
mod deletion_check;
use deletion_check::deletion_check_error;
mod new_baseline;
pub(super) mod pending_change;
use super::session_metadata::SessionMetadata;
use super::{collector, lock, read_config, save_json, user_error, Config, Target};
use crate::history::delivery::{self, DeliveryJobConfig, SessionIdentity};
pub use crate::history::delivery_status::mode;
#[cfg(test)]
use crate::history::delivery_status::{delivery_failure_code, delivery_failure_message};
use crate::history::delivery_status::{paused, profile, UPGRADING};
use agent_relay_node::relay::conductor;
pub use crate::contract::account::SharingMode;
use anyhow::{ensure, Context, Result};
use clap::{Args, Subcommand};
use fs2::FileExt;
use rusqlite::Connection;
#[cfg(test)]
use selection_validation::validate_identities;
use selection_validation::{
    cloud_selection, deleted_uploads, parse_key, validate_mutation_identities,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(test)]
use session_rows::{pending_batches, session_rows_selected_within};
#[cfg(test)]
use session_rows::{session_rows, session_rows_within};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, SyncSender, TrySendError},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

/// Grok's pre-upgrade catalog rows have no `session_kind`. A selected-mode
/// process refreshes each explicitly selected Grok ID's provider catalog once
/// before its first delivery, then ordinary inventory watches later changes.
static GROK_SELECTION_DISCOVERED: OnceLock<Mutex<HashMap<PathBuf, HashSet<String>>>> =
    OnceLock::new();
pub use crate::history::probe::output::{emit, json_mode};

mod session_commands;
pub use session_commands::SessionCommand;
pub use session_rows::SessionList;
#[derive(Args)]
pub struct SessionPreview {
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u16).range(1..=100))]
    limit: u16,
    #[arg(long)]
    refresh: bool,
}
#[derive(Args)]
pub struct SessionReset {
    /// Clear local state and reset exclusions; rediscover original conversations.
    /// Keeps sign-in and cloud sessions. Requires RESET LOCAL SESSIONS confirmation.
    #[arg(long)]
    local: bool,
    #[command(flatten)]
    target: Target,
    #[arg(long)]
    confirmation: String,
}
#[derive(Args)]
pub struct SessionMutation {
    #[command(flatten)]
    target: Target,
    #[arg(long = "session", required = true)]
    keys: Vec<String>,
}
#[derive(Subcommand)]
pub enum SharingCommand {
    /// What each install on this computer shares. With no account and
    /// workspace it lists every install. Reads only each install's
    /// configuration, never local history, so it answers while a sync runs.
    Status(SharingStatus),
    Set(SharingSet),
    /// Discard a sharing update Agent Relay Cloud has not confirmed, keeping
    /// what was last confirmed, then start uploads again. A chat the update
    /// would have turned off keeps uploading; the output names it. An update
    /// Cloud already confirmed, or one that did not need Cloud, is finished
    /// on this computer instead.
    Cancel(Target),
}
#[derive(Args)]
pub struct SharingStatus {
    /// Only installs for this site.
    #[arg(long)]
    site_url: Option<String>,
    #[arg(long, requires = "workspace")]
    account: Option<String>,
    #[arg(long, requires = "account")]
    workspace: Option<String>,
}
#[derive(Args)]
pub struct SharingSet {
    #[command(flatten)]
    target: Target,
    #[arg(long, value_enum)]
    mode: SharingMode,
}

pub fn control_lock(directory: &Path) -> Result<fs::File> {
    super::private_directory(directory)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("desktop.lock"))?;
    file.try_lock_exclusive().map_err(|_| {
        if collector::replacement_in_progress(directory) {
            super::user_error(
                "Agent Relay is replacing the uploader. Wait for it to finish, then try again.",
            )
        } else {
            super::user_error("Another setup or upload change is in progress. Please try again.")
        }
    })?;
    Ok(file)
}

/// How long setup waits for a directory's control lock. A `reclaim` pass holds
/// it for bounded work, but opening a store an older build left behind can
/// migrate it, which takes minutes on a large one.
pub const SETUP_WAIT: Duration = Duration::from_secs(600);

/// Setup's control lock. Setup is a reconnect as often as a first sign-in, so
/// it waits out whatever holds the lock rather than fail: a `reclaim` pass on
/// a decommissioned directory, a replacement handoff starting a new build's
/// collector, or another control action. Each releases the collector lock
/// before this one.
pub fn setup_lock(directory: &Path, wait: Duration) -> Result<fs::File> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        match control_lock(directory) {
            Err(error)
                if error.downcast_ref::<super::UserError>().is_some()
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn wait_for_control_lock(directory: &Path) -> Result<fs::File> {
    super::private_directory(directory)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("desktop.lock"))?;
    file.lock_exclusive()?;
    Ok(file)
}
/// The install's store as its owner, which holds the collector lock.
fn db(directory: &Path) -> Result<Connection> {
    let conn = crate::history::delivery::open_db(&directory.join("history.db"))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}
/// The install's store for a control action that may run beside the collector.
pub(super) fn control_db(directory: &Path) -> Result<Connection> {
    let conn = open_control(directory)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}
/// A control action's store, refused in the desktop's words while the
/// collector upgrades local history.
pub(super) fn open_control(directory: &Path) -> Result<Connection> {
    delivery::open_control_db(&directory.join("history.db")).map_err(|error| {
        if delivery::is_upgrade_pending(&error) {
            user_error(UPGRADING)
        } else {
            error
        }
    })
}
fn read_db(directory: &Path) -> Result<Connection> {
    let conn = delivery::open_db_readonly(&directory.join("history.db"))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}
/// A saved JSON file, or its default when there is none.
fn saved<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T> {
    if !path.exists() {
        return Ok(T::default());
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn selected(directory: &Path) -> Result<Vec<SessionIdentity>> {
    saved(&directory.join("selected.json"))
}
fn excluded(conn: &Connection) -> Result<HashSet<SessionIdentity>> {
    let mut statement = conn.prepare("SELECT source,session_id FROM delivery_exclusions")?;
    let rows = statement.query_map([], |r| {
        Ok(SessionIdentity {
            source: r.get(0)?,
            session_id: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
pub fn enforce_selection(directory: &Path, config: &Config) -> Result<()> {
    if mode(config) != SharingMode::Selected {
        return Ok(());
    }
    enforce_selection_from(&db(directory)?, directory, config)
}

pub(crate) fn enforce_selection_from(
    conn: &Connection,
    directory: &Path,
    config: &Config,
) -> Result<()> {
    if mode(config) != SharingMode::Selected {
        return Ok(());
    }
    let selected = selected(directory)?;
    let session_job = delivery::is_session_job(&conn, &config.job_id)?;
    let explicit = if session_job {
        delivery::job_selected_sessions(&conn, &config.job_id)?
    } else {
        selected.clone()
    };
    let grok_ids: HashSet<String> = selected
        .iter()
        .chain(&explicit)
        .filter(|identity| identity.source == "grok")
        .map(|identity| identity.session_id.clone())
        .collect();
    if !grok_ids.is_empty() {
        let discovered = GROK_SELECTION_DISCOVERED.get_or_init(|| Mutex::new(HashMap::new()));
        let needs_refresh = {
            let entries = discovered.lock().unwrap_or_else(|e| e.into_inner());
            !entries
                .get(directory)
                .is_some_and(|seen| grok_ids.is_subset(seen))
        };
        if needs_refresh {
            // Shallow discovery updates old NULL kinds from `summary.json`.
            // It must finish before a selected-mode job can claim a batch.
            super::history::discover_grok_selection_checked(
                &directory.join("history.db"),
                &grok_ids.iter().cloned().collect::<Vec<_>>(),
                || false,
            )?;
            discovered
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(directory.to_path_buf())
                .or_default()
                .extend(grok_ids);
        }
    }
    let mut kept = Vec::with_capacity(selected.len());
    for identity in &selected {
        if !delivery::native_grok_subagent(&conn, identity)? {
            kept.push(identity.clone());
        }
    }
    if !session_job {
        delivery::adopt_session_job(&conn, &config.job_id, &kept)?;
    } else if explicit.iter().try_fold(false, |found, identity| {
        Ok::<_, anyhow::Error>(found || delivery::native_grok_subagent(&conn, identity)?)
    })? {
        // This fences pending batches as well as removing the old member.
        // A child with an observed parent may still join through that parent.
        delivery::sync_delegated_members(&conn, &config.job_id)?;
    }
    if kept != selected {
        save_json(&directory.join("selected.json"), &kept)?;
    }
    Ok(())
}

pub fn installs() -> Result<()> {
    emit(installs_value(
        &super::home()?.join(".agentworkforce/probe"),
    )?);
    Ok(())
}
/// Every install under `root` with a `config.json`. A decommissioned install
/// has none, so it is never listed.
///
/// A listed install is connected, whatever this build can read of it: one a
/// newer build set up or last ran carries `upgrade_required`, and a store this
/// build cannot read leaves `paused` unknown. A workspace whose collector is
/// running is never reported as signed out.
fn installs_value(root: &Path) -> Result<Value> {
    let mut installs = Vec::new();
    if root.exists() {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if let Some(install) = listed_install(&entry.path()) {
                installs.push(install);
            }
        }
    }
    installs.sort_by_key(|v| v["directory"].as_str().unwrap_or_default().to_owned());
    Ok(json!({"installs":installs}))
}
fn listed_install(directory: &Path) -> Option<Value> {
    let mut install = match read_config(directory) {
        Ok(config) => {
            let paused = paused(directory, &config).ok();
            let mut install = profile(directory, &config, paused.unwrap_or(false)).ok()?;
            install["paused"] = json!(paused);
            install["upgrade_required"] = json!(collector::newer_build(directory));
            install
        }
        Err(_) => newer_install(directory)?,
    };
    install["collector_version"] = json!(collector::collector_version(directory));
    Some(install)
}
/// The identity of an install whose `config.json` a newer build wrote in a
/// format this build does not read. A malformed config in this build's own
/// format is not an install.
fn newer_install(directory: &Path) -> Option<Value> {
    let config: Value =
        serde_json::from_slice(&fs::read(directory.join("config.json")).ok()?).ok()?;
    if config["version"].as_u64()? <= u64::from(super::CONFIG_VERSION) {
        return None;
    }
    let field = |name: &str| config[name].as_str();
    Some(json!({"directory":directory, "site_url":field("site_url")?,
        "account_id":field("account_id")?, "account_email":field("account_email"),
        "account_name":field("account_name"), "account_avatar_url":field("account_avatar_url"),
        "workspace_id":field("workspace_id")?, "org_id":field("org_id"),
        "running":collector::running(directory).ok()?, "paused":null, "upgrade_required":true}))
}
/// Starts the install's collector, replacing one an older build launched.
/// `replace_same_release` (`start --replace-same-release`, which the desktop
/// passes when its core is the default one) also replaces another build of
/// this release (`collector::outdated`).
pub fn start(directory: &Path, replace_same_release: bool) -> Result<()> {
    let _control = control_lock(directory)?;
    // A collector keeps running the build that launched it, so an update
    // reaches uploads only once that collector is replaced.
    if collector::running(directory)? && collector::outdated(directory, replace_same_release) {
        collector::stop_for_replacement(directory)?;
    }
    let running = collector::running(directory)?;
    if !running {
        // A live newer build claims this collector and may have upgraded its
        // store past what this build reads; a dead claim refuses nothing.
        collector::ensure_no_live_newer_claim(directory)?;
        start_stopped(directory)?;
    }
    emit(json!({"running":true, "started":!running}));
    Ok(())
}

pub fn start_stopped(directory: &Path) -> Result<()> {
    let guard = lock(directory)?;
    // The desktop starts a stopped install every minute; a change waiting
    // out a Cloud failure is replayed on its backoff, not on every tick.
    pending_change::ensure_due(directory, collector::now())?;
    recover(directory)?;
    read_config(directory)?;
    drop(guard);
    collector::start_background(directory)
}

/// A bounded interactive replacement hands ownership to this detached helper.
/// It holds the desktop control lock until the old generation releases the
/// collector lock, then starts the new build. If another generation has
/// already replaced the expected one, that owner wins and this helper exits.
pub fn complete_replacement(directory: &Path, expected_startup_id: &str) -> Result<()> {
    complete_replacement_with(directory, expected_startup_id, &start_stopped)
}

fn complete_replacement_with(
    directory: &Path,
    expected_startup_id: &str,
    start: &dyn Fn(&Path) -> Result<()>,
) -> Result<()> {
    let _control = wait_for_control_lock(directory)?;
    while collector::running(directory)? {
        let current = fs::read(directory.join("runtime.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .and_then(|runtime| runtime["startup_id"].as_str().map(str::to_owned));
        if current
            .as_deref()
            .is_some_and(|id| id != expected_startup_id)
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    start(directory)
}
/// The install's status, judged as a build that does not replace another
/// build of its release: the desktop reads status in process instead.
pub fn status(directory: &Path) -> Result<()> {
    emit(crate::history::delivery_status::status(directory, false)?);
    Ok(())
}
pub fn sessions(command: SessionCommand) -> Result<()> {
    if let SessionCommand::Reset(options) = command {
        return if options.local {
            super::session_reset::reset_mode(
                &options.target.directory()?,
                &options.confirmation,
                true,
            )
        } else {
            super::session_reset::reset(&options.target.directory()?, &options.confirmation)
        };
    }
    let _reader = command
        .requires_reader()
        .then(super::session_reset::reader_lock)
        .transpose()?;
    match command {
        SessionCommand::Reset(_) => unreachable!(),
        SessionCommand::Read(options) => super::transcript::read(options)?,
        SessionCommand::NamingCheckpoint(options) => super::transcript::naming_checkpoint(options)?,
        SessionCommand::Preview(options) => session_commands::preview(options)?,

        SessionCommand::List(options) => session_rows::list(options)?,
        SessionCommand::Include(options) => {
            change(&options.target.directory()?, None, &options.keys, true)?
        }
        SessionCommand::Delete(options) => change_with_cloud(
            &options.target.directory()?,
            None,
            &options.keys,
            false,
            true,
        )?,
        SessionCommand::Exclude(options) => {
            change(&options.target.directory()?, None, &options.keys, false)?
        }
    }
    Ok(())
}
mod preview;
use preview::{preview_response, Preview};

/// Where a session listing keeps its proofs of what is uploaded.
const STATUS_CACHE: &str = "session-status.json";

mod ranking;
use ranking::*;

/// A fast first paint from the collector's durable inventory. No transcript
/// opens, pending-batch parsing, or proof of upload completion is required.
/// Included rows stay "checking" until the background pass proves their state.
fn catalog_session_rows(directory: &Path, config: &Config, limit: usize) -> Result<Vec<Value>> {
    let conn = read_db(directory)?;
    let positions = delivery::upload_positions(&conn, &config.job_id)?;
    let store = super::history::open_read(&directory.join("history.db"))?;
    let sessions = super::history::catalog(
        &store,
        ai_hist::SessionScope::All,
        recency_candidate_limit(limit),
    )?;
    rank_catalog(sessions, limit, false, &store).into_iter().map(|ranked| {
        let session = ranked.session;
        let identity = SessionIdentity { source: session.source.as_str().into(), session_id: session.session_id.clone() };
        let included = delivery::is_shareable(&conn, &identity)?
            && (!positions.scoped() || positions.member(&identity));
        Ok(json!({"avatar":ranked.profile.and_then(|profile|profile.avatar),"models":session.models, "source":identity.source,"session_id":identity.session_id,
            "cwd":session.cwd,"git_branch":session.git_branch,
            "first_activity_ms":session.first_activity_ms,"last_activity_ms":ranked.last_activity_ms,
            "is_agent":ranked.is_agent,"host":conductor::host(session.cwd.as_deref()),"originator":session.originator.clone(),"title":title(&session),
            "included":included,"status":if included {"checking"} else {"not_shared"}}))
    }).collect()
}

/// The harness's title from RelayHistory, when present and non-blank.
fn catalog_title(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|title| !title.is_empty())
}

/// The catalog title, else the first prompt, last assistant text or session id,
/// trimmed of surrounding spaces and cut to 120 characters.
fn title(session: &ai_hist::CatalogSession) -> String {
    crate::history::session_query::catalog_title(session)
}

fn mark_pending(
    pending: &mut HashMap<SessionIdentity, bool>,
    identity: SessionIdentity,
    leased: bool,
) {
    pending
        .entry(identity)
        .and_modify(|active| *active |= leased)
        .or_insert(leased);
}
/// How a person is told what `mode` shares.
pub fn describe_sharing(mode: SharingMode) -> &'static str {
    match mode {
        SharingMode::All => "all sessions, including ones from before setup",
        SharingMode::New => "only sessions started after setup",
        SharingMode::Selected => "only the sessions you selected",
    }
}
/// The sharing of every install under `root` matching `options`. With an
/// account and workspace it names exactly that install (on `--site-url`, or
/// the site this build is made for) and fails when it is not set up here.
fn sharing_status_value(root: &Path, options: &SharingStatus) -> Result<Value> {
    let site = options
        .site_url
        .as_deref()
        .map(super::cloud::site_origin)
        .transpose()?;
    let target = options.account.as_deref().zip(options.workspace.as_deref());
    let target_site = site
        .clone()
        .unwrap_or_else(|| agent_relay_node::relay::links::built_in_site_url().into());
    let mut installs = Vec::new();
    if root.exists() {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let directory = entry.path();
            let entry = match read_config(&directory) {
                Ok(config) => sharing_entry(&directory, &config),
                Err(_) => match newer_sharing_entry(&directory) {
                    Some(entry) => entry,
                    None => continue,
                },
            };
            let field = |name: &str| entry[name].as_str().unwrap_or_default();
            let wanted = match target {
                Some((account, workspace)) => {
                    field("site_url") == target_site
                        && field("account_id") == account
                        && field("workspace_id") == workspace
                }
                None => site.as_ref().is_none_or(|site| site == field("site_url")),
            };
            if wanted {
                installs.push(entry);
            }
        }
    }
    if target.is_some() && installs.is_empty() {
        return Err(user_error(
            "No install for that account and workspace is set up on this computer.",
        ));
    }
    installs.sort_by_key(|v| v["directory"].as_str().unwrap_or_default().to_owned());
    Ok(json!({ "installs": installs }))
}
fn sharing_status(options: &SharingStatus) -> Result<()> {
    let value = sharing_status_value(&super::home()?.join(".agentworkforce/probe"), options)?;
    if json_mode() {
        emit(value);
        return Ok(());
    }
    let installs = value["installs"].as_array().cloned().unwrap_or_default();
    if installs.is_empty() {
        println!("No installs are set up on this computer.");
    }
    for install in installs {
        let shares = match serde_json::from_value(install["sharing_mode"].clone()) {
            Ok(mode) => format!("shares {}", describe_sharing(mode)),
            Err(_) => "set up by a newer version; update to see what it shares".into(),
        };
        println!(
            "{} account {} workspace {}: {}{}.",
            install["site_url"].as_str().unwrap_or_default(),
            install["account_id"].as_str().unwrap_or_default(),
            install["workspace_id"].as_str().unwrap_or_default(),
            shares,
            if install["change_pending"] == true {
                " (a sharing change is being applied)"
            } else {
                ""
            },
        );
    }
    Ok(())
}
/// The sharing line plain `status` prints; nothing when the install's
/// configuration is unreadable.
pub fn print_sharing_line(directory: &Path) {
    if let Some(line) = sharing_line(directory) {
        humanln!("{line}");
    }
}
fn sharing_line(directory: &Path) -> Option<String> {
    let config = read_config(directory).ok()?;
    Some(format!("Sharing: {}.", describe_sharing(mode(&config))))
}
pub fn sharing(command: SharingCommand) -> Result<()> {
    match command {
        SharingCommand::Status(options) => sharing_status(&options),
        SharingCommand::Set(options) => {
            change(&options.target.directory()?, Some(options.mode), &[], true)
        }
        SharingCommand::Cancel(target) => cancel_change(&target.directory()?),
    }
}

/// `sharing cancel`: under both locks, set aside or finish the pending
/// change (see `pending_change::cancel_locked`), then start the collector
/// the pending change was fencing. With nothing pending it does nothing, and
/// so needs neither lock's owner to stop. Its result is reported even when
/// the start that follows fails; that failure is then returned too.
fn cancel_change(directory: &Path) -> Result<()> {
    let _control = wait_for_control_lock(directory)?;
    if !pending_change::pending(directory) {
        emit(json!({"cancelled": false, "change_pending": false}));
        return Ok(());
    }
    let guard = lock(directory)?;
    let mut value = pending_change::cancel_locked(directory)?;
    drop(guard);
    let started = (|| -> Result<bool> {
        if read_config(directory).is_err() || collector::running(directory)? {
            return Ok(false);
        }
        // As `start`: never start this build over a store a live newer
        // build claims.
        collector::ensure_no_live_newer_claim(directory)?;
        start_stopped(directory)?;
        Ok(true)
    })();
    value["started"] = json!(matches!(started, Ok(true)));
    emit(value);
    started.map(|_| ())
}

#[derive(Serialize, Deserialize)]
struct ChangePlan {
    config: Config,
    job: DeliveryJobConfig,
    selected: Vec<SessionIdentity>,
    excluded: Vec<SessionIdentity>,
    /// None is an older plan: keep every ambiguous exclusion as a user denial.
    #[serde(default)]
    user_excluded: Option<Vec<SessionIdentity>>,
    paused: bool,
    #[serde(default)]
    delta: Option<(Vec<SessionIdentity>, bool)>,
    #[serde(default)]
    cloud_selection: Option<CloudSelection>,
    /// Cloud confirmed `cloud_selection`; a replay finishes the local half
    /// without asking Cloud again.
    #[serde(default)]
    cloud_confirmed: bool,
    /// Failed replays in a row, and when a supervised replay may try again.
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    not_before_ms: i64,
    /// The last failure's user-facing text.
    #[serde(default)]
    last_error: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct CloudSelection {
    enabled: bool,
    sessions: Vec<SessionIdentity>,
    deleted: HashMap<String, Vec<SessionIdentity>>,
}
fn change(
    directory: &Path,
    requested: Option<SharingMode>,
    keys: &[String],
    include: bool,
) -> Result<()> {
    change_with_cloud(directory, requested, keys, include, false)
}
fn change_with_cloud(
    directory: &Path,
    requested: Option<SharingMode>,
    keys: &[String],
    include: bool,
    delete: bool,
) -> Result<()> {
    // Independent row requests queue here instead of rejecting another row as busy.
    let _control = wait_for_control_lock(directory)?;
    new_baseline::refuse_after_reset(requested, keys, include)?;
    let identities_requested: Vec<_> = keys
        .iter()
        .map(|key| parse_key(key))
        .collect::<Result<_>>()?;
    // Reject stale keys while the collector is still running. Rebuild the plan
    // under collector.lock after stopping so newly captured sessions are seen.
    let was_running = collector::running(directory)?;
    let config = read_config(directory)?;
    if !delete
        && sharing_plan::already_applied(
            directory,
            &config,
            keys,
            &identities_requested,
            requested,
            include,
        )?
    {
        return sharing_plan::record_choice(directory, config, requested);
    }
    selection_validation::preflight_plan(
        directory,
        config.clone(),
        requested,
        &identities_requested,
        include,
        delete,
    )?;
    if delete {
        // Upload credentials are scoped to this attached install. The desktop
        // command starts without the collector's RELAYHISTORY_HOME, and must
        // never fall back to another install's or the CLI's stored session.
        std::env::set_var("RELAYHISTORY_HOME", directory);
        crate::history::destination::require_session_deletion(&config.history_url, &config.delivery_account)
            .map_err(deletion_check_error)?;
    }
    new_baseline::catalog_ahead(directory, requested);
    // Whether this request's own plan reached disk: only then can a replay
    // at restart complete it.
    let mut own_plan_saved = false;
    let changed = (|| -> Result<()> {
        if was_running {
            collector::stop_for_change(directory)?;
        }
        let _guard = lock(directory)?;
        let earlier_pending = directory.join(pending_change::PLAN).exists();
        let config = new_baseline::recovered_config(directory, requested).map_err(|error| {
            if earlier_pending && directory.join(pending_change::PLAN).exists() {
                // An earlier pending change blocks this one: say so, with
                // the earlier change's own reason, rather than let it look
                // like this change failed on its own and later "come back"
                // (customer-success #12).
                earlier_change_error(error)
            } else {
                error
            }
        })?;
        let conn = db(directory)?;
        let mut plan = selection_validation::plan(
            &conn,
            directory,
            config,
            requested,
            &identities_requested,
            include,
            delete,
        )?;
        let restored_keys = if requested == Some(SharingMode::All) {
            deleted_uploads(directory)?.into_keys().collect::<Vec<_>>()
        } else {
            keys.to_vec()
        };
        plan.cloud_selection = cloud_selection(directory, &restored_keys, include, delete)?;
        save_json(&directory.join("sharing-change.json"), &plan)?;
        own_plan_saved = true;
        apply_plan(directory, plan)
    })();
    // A child refuses to run while a durable change is pending. Finish its
    // replay under collector.lock before launching the replacement process.
    let restart = (|| -> Result<bool> {
        if was_running && !collector::running(directory)? {
            let recovered = prepare_restart(directory)?;
            collector::start_background(directory)?;
            return Ok(recovered);
        }
        Ok(false)
    })();
    match (changed, restart) {
        (Err(change), Err(restart)) => {
            return Err(anyhow::anyhow!(
                "sharing change failed: {change:#}; collector restoration also failed: {restart:#}"
            ))
        }
        // A transient apply failure can be fully resolved by replaying the
        // durable plan before restart; report success once it is committed.
        // Only this request's own plan counts: replaying an older pending
        // plan says nothing about a request that failed before saving one.
        (Err(_), Ok(true)) if own_plan_saved => {}
        (Err(change), Ok(true)) => return Err(change),
        (Err(change), Ok(false)) => return Err(change),
        (Ok(()), Err(restart)) => return Err(restart),
        (Ok(()), Ok(_)) => {}
    }
    let regenerated =
        requested.is_some() || mode(&read_config(directory)?) != SharingMode::Selected;
    if let Some(mode) = requested {
        emit(json!({"sharing_mode":mode,"regenerated":regenerated}));
    } else if include {
        emit(json!({"included":keys,"regenerated":regenerated}));
    } else {
        emit(json!({"excluded":keys,"regenerated":regenerated}));
    }
    Ok(())
}
fn prepare_restart(directory: &Path) -> Result<bool> {
    let _guard = lock(directory)?;
    let pending = directory.join("sharing-change.json").exists();
    recover(directory)?;
    Ok(pending)
}
/// Caller owns collector.lock and desktop.lock. A durable plan survives every
/// partial write; replay is idempotent, with delivery stopped until completion.
pub fn recover(directory: &Path) -> Result<()> {
    if directory.join(pending_change::PLAN).exists() {
        // Replay reuses the install's credential store for the Cloud step.
        std::env::set_var("RELAYHISTORY_HOME", directory);
    }
    recover_with(directory, send_to_cloud)
}
/// [`recover`] with the Cloud step given. A failed replay is recorded so the
/// next supervised one backs off (`pending_change`).
fn recover_with(
    directory: &Path,
    send: impl Fn(&Config, &str, &CloudSelection) -> Result<()>,
) -> Result<()> {
    super::session_reset::recover(directory)?;
    let path = directory.join(pending_change::PLAN);
    if path.exists() {
        let replayed = serde_json::from_slice(&fs::read(path)?)
            .map_err(anyhow::Error::from)
            .and_then(|plan| apply_plan_with_cloud(directory, plan, send));
        if let Err(error) = replayed {
            let _ = pending_change::record_failure(directory, &error, collector::now());
            return Err(error);
        }
    }
    Ok(())
}
fn send_to_cloud(config: &Config, origin: &str, selection: &CloudSelection) -> Result<()> {
    crate::history::destination::set_session_uploads(
        &config.history_url,
        &config.delivery_account,
        &config.account_id,
        origin,
        &selection.sessions,
        selection.enabled,
    )
    .map_err(cloud_selection_error)
}
fn apply_plan(directory: &Path, plan: ChangePlan) -> Result<()> {
    // Recovery and re-inclusion also run as standalone desktop commands.
    // Reuse the install's credential store for every Cloud consent change.
    std::env::set_var("RELAYHISTORY_HOME", directory);
    apply_plan_with_cloud(directory, plan, send_to_cloud)
}
fn apply_plan_with_cloud(
    directory: &Path,
    mut plan: ChangePlan,
    send: impl Fn(&Config, &str, &CloudSelection) -> Result<()>,
) -> Result<()> {
    let conn = db(directory)?;
    if plan.cloud_selection.is_some() && !plan.cloud_confirmed {
        let origin: String = conn.query_row(
            "SELECT origin_id FROM delivery_origin WHERE singleton=1",
            [],
            |row| row.get(0),
        )?;
        send(&plan.config, &origin, plan.cloud_selection.as_ref().unwrap())?;
        // Record Cloud's confirmation before the local half, so a replay
        // after a local failure does not ask Cloud again and `sharing
        // cancel` knows this change is part of the confirmed state.
        plan.cloud_confirmed = true;
        save_json(&directory.join(pending_change::PLAN), &plan)?;
    }
    if let Some(selection) = &plan.cloud_selection {
        save_json(&directory.join("deleted-uploads.json"), &selection.deleted)?;
    }
    if let Some((identities, include)) = &plan.delta {
        // Adoption preserves pending batches and retries. It is idempotent
        // across a crash between any two steps of this intent.
        delivery::adopt_session_job(&conn, &plan.config.job_id, &selected(directory)?)?;
        for identity in identities {
            selection_validation::apply_member_change(
                &conn,
                &plan.config.job_id,
                identity,
                *include,
            )?;
        }
        save_json(&directory.join("selected.json"), &plan.selected)?;
        save_json(&directory.join("config.json"), &plan.config)?;
        fs::remove_file(directory.join("sharing-change.json"))?;
        return Ok(());
    }
    for job in delivery::list_jobs(&conn)? {
        if job.state != "cancelled"
            && job.config.destination_id == plan.job.destination_id
            && job.config.instance_id == plan.job.instance_id
            && job.config.account_id == plan.job.account_id
        {
            delivery::cancel_job(&conn, &job.job_id)?;
        }
    }
    sharing_plan::apply_exclusions(&conn, &plan)?;
    let job = if mode(&plan.config) == SharingMode::Selected {
        let job = delivery::create_session_job(&conn, &plan.job, collector::now())?;
        for identity in &plan.selected {
            delivery::set_job_session(&conn, &job.job_id, identity, true)?;
        }
        job
    } else {
        delivery::create_job(&conn, &plan.job, collector::now())?
    };
    if plan.paused {
        delivery::pause_job(&conn, &job.job_id)?;
    }
    plan.config.job_id = job.job_id;
    save_json(&directory.join("selected.json"), &plan.selected)?;
    save_json(&directory.join("config.json"), &plan.config)?;
    fs::remove_file(directory.join("sharing-change.json"))?;
    Ok(())
}
pub fn disconnect(directory: &Path) -> Result<()> {
    let _control = control_lock(directory)?;
    collector::stop(directory)?;
    let _guard = lock(directory)?;
    let config = super::saved_config(directory)?.context("No saved workspace connection")?;
    std::env::set_var("RELAYHISTORY_HOME", directory);
    if let Ok(Some(auth)) = crate::history::cloud::load_auth(Some(&config.history_url)) {
        let token = auth.refresh_token.as_deref().unwrap_or(&auth.access_token);
        let _ = crate::history::cloud::history_agent()
            .timeout(Duration::from_secs(5))
            .redirects(0)
            .build()
            .post(&format!("{}/v1/auth/token/revoke", config.history_url))
            .send_json(json!({"token":token}));
    }
    retain_signed_out_install(directory)?;
    emit(json!({"disconnected":true}));
    Ok(())
}

/// Keep the exact job, pending batches, acknowledgements and selection. Without
/// config.json neither discovery nor a collector can restart this installation.
/// The rename is the sign-out fence; retries finish credential cleanup even if
/// the process stopped immediately after it. Only authenticated setup restores it.
fn retain_signed_out_install(directory: &Path) -> Result<()> {
    let config = directory.join("config.json");
    if config.exists() {
        fs::rename(config, directory.join("signed-out.json"))?;
    }
    let stages = directory.join("stages");
    if stages.exists() {
        fs::remove_dir_all(stages)?;
    }
    crate::history::devin_cloud::forget_workspace_credential(directory)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::control::{compact_value, pause, retry_value};
    mod oops_window;
    #[test]
    fn preview_contains_titles_without_upload_permission_or_transcript_data() {
        let response = super::preview_response(&[super::Preview {
            avatar: None,
            models: vec![],
            reasoning_effort: None,
            source: "claude",
            session_id: "one".into(),
            title: None,
            first_prompt: Some("A local title".into()),
            cwd: None,
            git_branch: None,
            first_activity_ms: None,
            last_activity_ms: Some(1234),
            is_agent: false,
            originator: Some("claude-desktop".into()),
        }]);
        let row = &response["sessions"][0];
        assert_eq!(row["title"], "A local title");
        assert_eq!(row["included"], false);
        assert_eq!(row["status"], "unknown");
        assert_eq!(row["last_activity_ms"], 1234);
        assert_eq!(row["is_agent"], false);
        assert!(row.get("last_assistant_text").is_none());
        assert!(row.get("raw_path").is_none());
        assert!(row["host"].is_null());
        assert_eq!(row["originator"], "claude-desktop");
    }

    #[test]
    fn a_conductor_session_is_badged_in_the_preview_too() {
        let response = super::preview_response(&[super::Preview {
            avatar: None,
            models: vec![],
            reasoning_effort: None,
            source: "codex",
            session_id: "one".into(),
            title: None,
            first_prompt: Some("Check in".into()),
            cwd: Some("/Users/me/conductor/workspaces/app/caracas".into()),
            git_branch: None,
            first_activity_ms: None,
            last_activity_ms: None,
            is_agent: false,
            originator: None,
        }]);
        assert_eq!(response["sessions"][0]["host"], "conductor");
        let response = super::preview_response(&[super::Preview {
            avatar: None,
            models: vec![],
            reasoning_effort: None,
            source: "codex",
            session_id: "one".into(),
            title: None,
            first_prompt: Some(
                "<system_instruction>\nYou are working inside Conductor.\n</system_instruction>\n\nCheck in".into(),
            ),
            cwd: Some("/Users/me/conductor/workspaces/app/caracas".into()),
            git_branch: None,
            first_activity_ms: None,
            last_activity_ms: None,
            is_agent: false,
            originator: None,
        }]);
        assert_eq!(response["sessions"][0]["title"], "Check in");
    }

    use super::*;
    use clap::Parser;

    /// Status after a collector pass: the pass brings the session census up
    /// to the store, then status reads its counts.
    fn status_value(directory: &Path) -> Result<Value> {
        // Only a store the collector already upgraded: a pass over an older
        // one migrates it first, which these reads must never do.
        if delivery::ensure_current(&directory.join("history.db")).is_ok() {
            delivery::refresh_session_census(&db(directory)?)?;
        }
        crate::history::delivery_status::status(directory, false)
    }

    #[test]
    fn delivery_failures_are_truthful_and_never_echo_receiver_content() {
        assert!(delivery_failure_message("receiver_rejected")
            .starts_with("The server rejected an upload."));
        assert!(delivery_failure_message("receiver_rejected").contains("Uploads are paused"));
        assert!(delivery_failure_message("invalid_payload").contains("prepared safely"));
        assert!(delivery_failure_message("authentication_required").contains("sign in"));
        assert!(delivery_failure_message("rate_limited").contains("retry"));
        assert!(delivery_failure_message("delivery_conflict").contains("conflict"));
        assert_eq!(
            delivery_failure_code("delivery_conflict"),
            Some("delivery_conflict")
        );
        assert_eq!(delivery_failure_code("untrusted receiver body"), None);
        assert!(!delivery_failure_message("transient").contains("connection"));
        assert_eq!(
            delivery_failure_message("untrusted receiver body"),
            delivery_failure_message("transient")
        );
    }

    /// A job waiting on sign-in reports why renewal failed, as a code and a
    /// fixed sentence, until renewal succeeds.
    #[test]
    fn a_job_blocked_on_sign_in_names_why_renewal_failed() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        conn.execute(
            "UPDATE delivery_jobs SET state='blocked', failure='authentication_required' WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        drop(conn);
        let status = status_value(dir.path()).unwrap();
        assert_eq!(
            status["delivery"]["failure_code"],
            "authentication_required"
        );
        assert!(status["delivery"].get("renewal_failure").is_none());

        fs::write(
            dir.path().join("renewal.json"),
            json!({"failure": "cloud_refused", "at_ms": 1}).to_string(),
        )
        .unwrap();
        let status = status_value(dir.path()).unwrap();
        assert_eq!(status["delivery"]["renewal_failure"], "cloud_refused");
        assert!(status["delivery"]["failure"]
            .as_str()
            .unwrap()
            .contains("refused to renew"));
    }

    /// With a sharing update pending, retry brings its replay forward and
    /// leaves the job alone; an update this build cannot read is named, with
    /// how to discard it (customer-success #12).
    #[test]
    fn retry_with_a_sharing_update_pending_replays_it_next() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        conn.execute(
            "UPDATE delivery_jobs SET state='blocked', failure='invalid_payload' WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        save_json(&dir.path().join("sharing-change.json"), &json!({})).unwrap();
        let error = retry_value(dir.path()).unwrap_err();
        assert!(error.to_string().contains("sharing cancel"));

        let mut plan =
            make_plan(&conn, dir.path(), config.clone(), Some(SharingMode::Selected), &[], true)
                .unwrap();
        plan.attempts = 3;
        // Within the longest backoff: a wait beyond it reads as a clock fault.
        plan.not_before_ms = collector::now() + 30 * 60_000;
        save_json(&dir.path().join("sharing-change.json"), &plan).unwrap();
        assert!(pending_change::ensure_due(dir.path(), collector::now()).is_err());
        assert_eq!(retry_value(dir.path()).unwrap()["change_pending"], true);
        pending_change::ensure_due(dir.path(), collector::now()).unwrap();
        assert_eq!(
            delivery::status(&conn, &config.job_id).unwrap().state,
            "blocked"
        );
    }

    /// Retry restarts a stopped job; a paused one stays paused.
    #[test]
    fn retry_restarts_a_stopped_job_and_leaves_a_paused_one() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        conn.execute(
            "UPDATE delivery_jobs SET state='blocked', failure='invalid_payload' WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        assert_eq!(retry_value(dir.path()).unwrap()["retried"], true);
        let job = delivery::status(&conn, &config.job_id).unwrap();
        assert_eq!(job.state, "active");
        assert_eq!(job.failure, None);
        assert_eq!(job.next_attempt_ms, 0);

        delivery::pause_job(&conn, &config.job_id).unwrap();
        assert_eq!(retry_value(dir.path()).unwrap()["retried"], false);
        assert_eq!(
            delivery::status(&conn, &config.job_id).unwrap().state,
            "paused"
        );
    }

    /// Retry also wakes an active job waiting out a transient failure's
    /// backoff, so a receiver that recovered is tried at once, and a
    /// rate-limited wait longer than the transient ceiling, which only an
    /// older build's doubling backoff stores; a short rate-limited wait, the
    /// receiver's own Retry-After, stands.
    #[test]
    fn retry_wakes_a_transient_backoff_and_leaves_a_short_rate_limit() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        let soon = chrono::Utc::now().timestamp_millis() + 60 * 1_000;
        conn.execute(
            "UPDATE delivery_jobs SET state='active',failure='rate_limited',attempts=15,next_attempt_ms=? WHERE id=?",
            rusqlite::params![soon, &config.job_id],
        )
        .unwrap();
        assert_eq!(retry_value(dir.path()).unwrap()["retried"], false);
        assert_eq!(
            delivery::status(&conn, &config.job_id)
                .unwrap()
                .next_attempt_ms,
            soon
        );

        let later = chrono::Utc::now().timestamp_millis() + 20 * 60 * 1_000;
        conn.execute(
            "UPDATE delivery_jobs SET next_attempt_ms=? WHERE id=?",
            rusqlite::params![later, &config.job_id],
        )
        .unwrap();
        assert_eq!(retry_value(dir.path()).unwrap()["retried"], true);
        let job = delivery::status(&conn, &config.job_id).unwrap();
        assert_eq!(
            (job.failure, job.next_attempt_ms, job.attempts),
            (None, 0, 15)
        );
        conn.execute(
            "UPDATE delivery_jobs SET next_attempt_ms=? WHERE id=?",
            rusqlite::params![later, &config.job_id],
        )
        .unwrap();

        conn.execute(
            "UPDATE delivery_jobs SET failure='transient' WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        assert_eq!(retry_value(dir.path()).unwrap()["retried"], true);
        let job = delivery::status(&conn, &config.job_id).unwrap();
        assert_eq!(job.state, "active");
        assert_eq!(job.failure, None);
        assert_eq!(job.next_attempt_ms, 0);
        assert_eq!(job.attempts, 15);
    }

    #[test]
    fn persisted_conflict_without_a_cycle_keeps_its_typed_restart_stage() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        conn.execute(
            "UPDATE delivery_jobs SET state='blocked', failure='delivery_conflict' WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        drop(conn);

        let mut status = status_value(dir.path()).unwrap();
        assert!(status["last_cycle"].is_null());
        assert_eq!(status["delivery"]["failure_code"], "delivery_conflict");
        assert!(status["delivery"]["failure"]
            .as_str()
            .unwrap()
            .contains("conflict"));
        // A restarted Relay sees the persisted database status before a new
        // collector cycle exists. Exercise that boundary without depending on
        // a process table fixture for the test.
        status["running"] = json!(true);
        status["paused"] = json!(false);
        let status = crate::history::uploader::with_derived(status);
        assert_eq!(status["stage"], "conflict");
        assert!(status["stage_message"]
            .as_str()
            .unwrap()
            .contains("remain queued for repair"));
        let contract = crate::history::uploader::status_report(&status);
        assert_eq!(contract.stage, crate::contract::account::Stage::Conflict);
        assert!(contract.delivery.failure.unwrap().contains("conflict"));
    }

    /// Writes an install's configuration under `root` for sharing status.
    fn sharing_install(root: &Path, name: &str, site: &str, account: &str, mode: SharingMode) {
        let directory = root.join(name);
        fs::create_dir_all(&directory).unwrap();
        let config = Config {
            version: 1,
            site_url: site.into(),
            account_id: account.into(),
            account_email: None,
            account_name: None,
            account_avatar_url: None,
            workspace_name: None,
            org_id: "org".into(),
            workspace_id: "workspace".into(),
            // A local site's history is local too (`read_config` holds it to that).
            history_url: if site.starts_with("http://") {
                "http://127.0.0.1:8788".into()
            } else {
                "https://history.agentrelay.com".into()
            },
            cloud_history_origin: None,
            delivery_account: crate::history::destination::account_id("org", Some("workspace")),
            job_id: "job".into(),
            include_existing: mode == SharingMode::All,
            sharing_mode: Some(mode),
            acknowledge_uninspected_schedules: false,
            sharing_unchosen: false,
        };
        save_json(&directory.join("config.json"), &config).unwrap();
    }
    fn sharing_options(site: Option<&str>, target: Option<(&str, &str)>) -> SharingStatus {
        SharingStatus {
            site_url: site.map(Into::into),
            account: target.map(|t| t.0.into()),
            workspace: target.map(|t| t.1.into()),
        }
    }

    #[test]
    fn sharing_status_lists_every_install_from_configuration_alone() {
        let root = tempfile::tempdir().unwrap();
        sharing_install(
            root.path(),
            "b",
            "https://agentrelay.com",
            "two",
            SharingMode::New,
        );
        sharing_install(
            root.path(),
            "a",
            "https://agentrelay.com",
            "one",
            SharingMode::All,
        );
        fs::create_dir_all(root.path().join("unreadable")).unwrap();
        fs::write(root.path().join("stray-file"), "x").unwrap();
        fs::write(root.path().join("b/sharing-change.json"), "{}").unwrap();

        let value = sharing_status_value(root.path(), &sharing_options(None, None)).unwrap();
        let installs = value["installs"].as_array().unwrap();
        assert_eq!(installs.len(), 2);
        assert_eq!(installs[0]["account_id"], "one");
        assert_eq!(installs[0]["sharing_mode"], "all");
        assert_eq!(installs[0]["change_pending"], false);
        assert_eq!(installs[1]["account_id"], "two");
        assert_eq!(installs[1]["sharing_mode"], "new");
        assert_eq!(installs[1]["change_pending"], true);
        assert!(!root.path().join("a/history.db").exists());
    }

    #[test]
    fn sharing_status_filters_by_site_and_names_one_target() {
        let root = tempfile::tempdir().unwrap();
        // The install a target names without a site is on the site this
        // build is made for.
        let site = agent_relay_node::relay::links::built_in_site_url();
        sharing_install(root.path(), "a", site, "one", SharingMode::All);
        sharing_install(
            root.path(),
            "b",
            "http://127.0.0.1:8787",
            "one",
            SharingMode::Selected,
        );

        let value = sharing_status_value(
            root.path(),
            &sharing_options(Some("http://127.0.0.1:8787/"), None),
        )
        .unwrap();
        assert_eq!(value["installs"].as_array().unwrap().len(), 1);
        assert_eq!(value["installs"][0]["sharing_mode"], "selected");

        let value = sharing_status_value(
            root.path(),
            &sharing_options(None, Some(("one", "workspace"))),
        )
        .unwrap();
        assert_eq!(value["installs"].as_array().unwrap().len(), 1);
        assert_eq!(value["installs"][0]["site_url"], site);

        let value = sharing_status_value(
            root.path(),
            &sharing_options(Some("http://127.0.0.1:8787"), Some(("one", "workspace"))),
        )
        .unwrap();
        assert_eq!(value["installs"][0]["site_url"], "http://127.0.0.1:8787");
    }

    #[test]
    fn sharing_status_lists_an_install_a_newer_build_set_up() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("newer");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("config.json"),
            json!({"version": u64::from(super::super::CONFIG_VERSION) + 1,
                "site_url": agent_relay_node::relay::links::built_in_site_url(), "account_id": "one",
                "workspace_id": "workspace"})
            .to_string(),
        )
        .unwrap();
        let value = sharing_status_value(
            root.path(),
            &sharing_options(None, Some(("one", "workspace"))),
        )
        .unwrap();
        assert_eq!(value["installs"][0]["upgrade_required"], true);
        assert_eq!(value["installs"][0]["sharing_mode"], Value::Null);
    }

    #[test]
    fn sharing_status_for_a_missing_target_is_a_user_error() {
        let root = tempfile::tempdir().unwrap();
        sharing_install(
            root.path(),
            "a",
            "https://agentrelay.com",
            "one",
            SharingMode::All,
        );
        let error = sharing_status_value(
            root.path(),
            &sharing_options(None, Some(("other", "workspace"))),
        )
        .unwrap_err();
        let safe = error.downcast_ref::<super::super::UserError>().unwrap();
        assert!(safe.to_string().contains("No install for that account"));

        let empty = tempfile::tempdir().unwrap();
        let value =
            sharing_status_value(&empty.path().join("absent"), &sharing_options(None, None))
                .unwrap();
        assert_eq!(value["installs"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn plain_status_names_what_the_install_shares() {
        let root = tempfile::tempdir().unwrap();
        sharing_install(
            root.path(),
            "a",
            "https://agentrelay.com",
            "one",
            SharingMode::New,
        );
        assert_eq!(
            sharing_line(&root.path().join("a")).as_deref(),
            Some("Sharing: only sessions started after setup.")
        );
        assert_eq!(sharing_line(&root.path().join("missing")), None);
    }

    #[test]
    fn sharing_status_parses_its_flags() {
        let cli = super::super::Cli::try_parse_from([
            "probe",
            "sharing",
            "status",
            "--account",
            "one",
            "--workspace",
            "w",
        ]);
        assert!(cli.is_ok());
        assert!(super::super::Cli::try_parse_from([
            "probe",
            "sharing",
            "status",
            "--account",
            "one"
        ])
        .is_err());
    }

    pub(super) fn fixture(mode: SharingMode) -> (tempfile::TempDir, Config) {
        let dir = tempfile::tempdir().unwrap();
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','old','Fix authentication',10),('codex','recent','Add tests',20)", []).unwrap();
        let job = DeliveryJobConfig {
            destination_id: "relayhistory".into(),
            instance_id: "teams-probe".into(),
            account_id: crate::history::destination::account_id("org", Some("workspace")),
            mapping_version: crate::history::destination::MAPPING_VERSION.into(),
            selection: collector::selection(mode == SharingMode::All),
            limits: Default::default(),
        };
        if mode != SharingMode::All {
            collector::record_baseline(&conn, false).unwrap();
        }
        let job = delivery::create_job(&conn, &job, collector::now()).unwrap();
        let config = Config {
            version: 1,
            site_url: "https://agentrelay.com".into(),
            account_id: "account".into(),
            account_email: Some("person@example.com".into()),
            account_name: Some("Example Person".into()),
            account_avatar_url: Some("https://example.com/avatar.png".into()),
            workspace_name: Some("Acme".into()),
            org_id: "org".into(),
            workspace_id: "workspace".into(),
            history_url: "https://history.agentrelay.com".into(),
            cloud_history_origin: None,
            delivery_account: job.config.account_id,
            job_id: job.job_id,
            include_existing: mode == SharingMode::All,
            sharing_mode: Some(mode),
            acknowledge_uninspected_schedules: false,
            sharing_unchosen: false,
        };
        save_json(&dir.path().join("config.json"), &config).unwrap();
        (dir, config)
    }

    #[test]
    fn cloud_deletion_uses_the_attached_installs_auth_for_preflight_and_replay() {
        let Some(_home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::cloud_deletion_uses_the_attached_installs_auth_for_preflight_and_replay"
        ) else { return };
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, response, enabled) in [
                (200, r#"{"sessionDeletion":true}"#, None),
                (400, r#"{"error":{"code":"invalid_request"}}"#, Some(false)),
                (200, r#"{"updated":true}"#, Some(false)),
                (200, r#"{"updated":true}"#, Some(true)),
            ] {
                let deadline = Instant::now() + Duration::from_secs(10);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(5))
                        }
                        Err(error) => panic!("missing history request: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                requests.push(line);
                let mut authorized = false;
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with("authorization:") {
                        authorized = line
                            .split_once(':')
                            .is_some_and(|(_, value)| value.trim() == "Bearer install-token");
                    }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap();
                        }
                    }
                }
                assert!(authorized, "use only this install's token");
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                if !body.is_empty() {
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(
                        body,
                        json!({
                            "account_id": crate::history::destination::account_id("org", Some("workspace")),
                            "expected_user_id": "account",
                            "origin_id": body["origin_id"],
                            "sessions": [{"source":"codex", "session_id":"recent"}],
                            "enabled": enabled.unwrap(),
                        })
                    );
                    assert!(body["origin_id"].as_str().is_some_and(|v| !v.is_empty()));
                }
                write!(stream, "HTTP/1.1 {status} Reply\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
            }
            requests
        });
        let (dir, mut config) = fixture(SharingMode::Selected);
        config.history_url = site.clone();
        config.site_url = site.clone();
        save_json(&dir.path().join("config.json"), &config).unwrap();
        let identity = parse_key("codex:recent").unwrap();
        let conn = db(dir.path()).unwrap();
        delivery::adopt_session_job(&conn, &config.job_id, &[]).unwrap();
        delivery::include_job_session(&conn, &config.job_id, &identity).unwrap();
        save_json(&dir.path().join("selected.json"), &vec![identity.clone()]).unwrap();
        std::env::set_var("RELAYHISTORY_HOME", dir.path());
        crate::history::cloud::save_auth(&crate::history::cloud::StoredAuth {
            base_url: site,
            access_token: "install-token".into(),
            access_token_expires_at: Some("2100-01-01T00:00:00Z".into()),
            org_id: Some("org".into()),
            workspace_id: Some("workspace".into()),
            ..Default::default()
        })
        .unwrap();
        let unrelated = tempfile::tempdir().unwrap();
        std::env::set_var("RELAYHISTORY_HOME", unrelated.path());
        let error =
            change_with_cloud(dir.path(), None, &["codex:recent".into()], false, true).unwrap_err();
        assert!(error
            .to_string()
            .contains("Cloud could not apply this upload change"));
        assert!(!error.to_string().contains("Check your connection"));
        assert!(dir.path().join("sharing-change.json").exists());
        assert!(delivery::job_session_included(&conn, &config.job_id, &identity).unwrap());
        assert!(!delivery::is_explicitly_excluded(&conn, &identity).unwrap());
        // A server compatibility fix must let the existing durable intent
        // finish without the person deleting or selecting the session again.
        assert!(prepare_restart(dir.path()).unwrap());
        assert!(!dir.path().join("sharing-change.json").exists());
        assert!(!delivery::job_session_included(&conn, &config.job_id, &identity).unwrap());
        assert!(delivery::is_explicitly_excluded(&conn, &identity).unwrap());
        assert!(
            delivery::has_session(&conn, &identity).unwrap(),
            "keep local history"
        );
        assert_eq!(
            read_config(dir.path()).unwrap().sharing_mode,
            Some(SharingMode::Selected)
        );
        // Re-enabling a previously deleted upload has no deletion preflight;
        // its Cloud consent write must choose the install's auth independently.
        std::env::set_var("RELAYHISTORY_HOME", unrelated.path());
        change(dir.path(), None, &["codex:recent".into()], true).unwrap();
        assert!(delivery::job_session_included(&conn, &config.job_id, &identity).unwrap());
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("GET /v1/delivery/limits "));
        assert!(requests[1].starts_with("POST /v1/delivery/sessions/selection "));
        assert!(requests[2].starts_with("POST /v1/delivery/sessions/selection "));
        assert!(requests[3].starts_with("POST /v1/delivery/sessions/selection "));
    }

    #[test]
    fn cloud_deletion_includes_children_and_retains_their_identity_for_restore() {
        let (dir, _) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('claude','child','Child task',30)", []).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','edge','child','delegated','observed','fixture',1,1)", []).unwrap();
        let keys = vec!["claude:old".into()];
        let deletion = cloud_selection(dir.path(), &keys, false, true)
            .unwrap()
            .unwrap();
        assert!(deletion
            .sessions
            .contains(&parse_key("claude:old").unwrap()));
        assert!(deletion
            .sessions
            .contains(&parse_key("claude:child").unwrap()));
        save_json(&dir.path().join("deleted-uploads.json"), &deletion.deleted).unwrap();
        crate::history::delivery::test_evidence(&conn)
            .execute("DELETE FROM session_relationships", [])
            .unwrap();
        let restore = cloud_selection(dir.path(), &keys, true, false)
            .unwrap()
            .unwrap();
        assert!(restore
            .sessions
            .contains(&parse_key("claude:child").unwrap()));
        assert!(restore.deleted.is_empty());
    }

    #[test]
    fn cloud_deletion_replays_failed_intent_preserves_local_history_and_restores_explicitly() {
        let (dir, config) = fixture(SharingMode::Selected);
        let keys = vec!["codex:recent".to_string()];
        let identities = vec![parse_key(&keys[0]).unwrap()];
        let conn = db(dir.path()).unwrap();
        let initial = make_plan(&conn, dir.path(), config, None, &identities, true).unwrap();
        save_json(&dir.path().join("sharing-change.json"), &initial).unwrap();
        apply_plan(dir.path(), initial).unwrap();
        let config = read_config(dir.path()).unwrap();
        assert!(delivery::job_session_included(
            &conn,
            &config.job_id,
            &parse_key(&keys[0]).unwrap()
        )
        .unwrap());
        let mut plan = make_plan(&conn, dir.path(), config, None, &identities, false).unwrap();
        plan.cloud_selection = cloud_selection(dir.path(), &keys, false, true).unwrap();
        let path = dir.path().join("sharing-change.json");
        save_json(&path, &plan).unwrap();
        let result = apply_plan_with_cloud(dir.path(), plan, |_, _, _| anyhow::bail!("offline"));
        assert!(result.is_err());
        assert!(
            path.exists(),
            "An uncertain deletion must remain replayable, never silently resume uploading"
        );
        let plan = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        apply_plan_with_cloud(dir.path(), plan, |config, origin, selection| {
            assert!(!origin.is_empty());
            assert_eq!(config.workspace_id, "workspace");
            assert!(!selection.enabled);
            assert_eq!(selection.sessions, vec![parse_key("codex:recent").unwrap()]);
            Ok(())
        })
        .unwrap();
        assert!(!path.exists());
        let config = read_config(dir.path()).unwrap();
        assert!(!delivery::job_session_included(
            &conn,
            &config.job_id,
            &parse_key(&keys[0]).unwrap()
        )
        .unwrap());
        assert!(
            delivery::has_session(&conn, &parse_key(&keys[0]).unwrap()).unwrap(),
            "Local history is retained"
        );
        assert!(deleted_uploads(dir.path()).unwrap().contains_key(&keys[0]));
        let mut plan = make_plan(&conn, dir.path(), config, None, &identities, true).unwrap();
        plan.cloud_selection = cloud_selection(dir.path(), &keys, true, false).unwrap();
        save_json(&path, &plan).unwrap();
        apply_plan_with_cloud(dir.path(), plan, |_, _, selection| {
            assert!(selection.enabled);
            assert_eq!(selection.sessions.len(), 1);
            Ok(())
        })
        .unwrap();
        assert!(deleted_uploads(dir.path()).unwrap().is_empty());
        let config = read_config(dir.path()).unwrap();
        assert!(delivery::job_session_included(
            &conn,
            &config.job_id,
            &parse_key(&keys[0]).unwrap()
        )
        .unwrap());
    }

    #[test]
    fn catalog_titles_reach_preview_and_upload_session_lists() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "UPDATE sessions SET title=?1, first_prompt=?2 WHERE session_id='recent'",
            [
                "  Fix session names  ",
                "<external_codex_apps_open_page>{\"page_id\":null}</external_codex_apps_open_page>",
            ],
        )
        .unwrap();
        let store = super::super::history::open_read(&dir.path().join("history.db")).unwrap();
        let previews: Vec<Preview> = rank_sessions(
            super::super::history::catalog(&store, ai_hist::SessionScope::All, 10).unwrap(),
            10,
            &store,
        )
        .into_iter()
        .map(Preview::from)
        .collect();
        assert_eq!(
            preview_response(&previews)["sessions"][0]["title"],
            "Fix session names"
        );
        assert_eq!(
            session_rows(dir.path(), &config, 10).unwrap()[0]["title"],
            "Fix session names"
        );
    }

    #[test]
    fn grok_bot_fixture_ignores_inherited_provider_locations() {
        let inherited = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "history::probe::bridge::tests::grok_bot_profiles_reach_preview_catalog_and_upload_lists",
                "--nocapture",
            ])
            .env_remove("AGENT_RELAY_PROBE_TEST_HOME")
            .env("XDG_CONFIG_HOME", inherited.path().join("config"))
            .env("APPDATA", inherited.path().join("roaming"))
            .env("GROK_BOT_USER_DATA", inherited.path().join("grok-bot"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn grok_bot_profiles_reach_preview_catalog_and_upload_lists() {
        let Some(home) = super::super::live::tests::isolated_home(
            "history::probe::bridge::tests::grok_bot_profiles_reach_preview_catalog_and_upload_lists",
        ) else {
            return;
        };
        #[cfg(target_os = "macos")]
        let root = home.join("Library/Application Support/Grok Bot/sand-client-persistence");
        #[cfg(target_os = "windows")]
        let root = home.join("AppData/Roaming/Grok Bot/sand-client-persistence");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let root = home.join(".config/Grok Bot/sand-client-persistence");
        fs::create_dir_all(&root).unwrap();
        // Test-only staging of the provider's native base32 filenames.
        let blob = |key: &str, value: Value| {
            let alphabet = b"abcdefghijklmnopqrstuvwxyz234567";
            let (mut bits, mut width) = (0u32, 0u8);
            let mut name = String::new();
            for byte in key.bytes() {
                bits = (bits << 8) | u32::from(byte);
                width += 8;
                while width >= 5 {
                    width -= 5;
                    name.push(alphabet[((bits >> width) & 31) as usize] as char);
                }
                bits &= (1 << width) - 1;
            }
            if width > 0 {
                name.push(alphabet[(bits << (5 - width)) as usize] as char);
            }
            fs::write(root.join(format!("{name}.blob")), value.to_string()).unwrap();
        };
        let bots = [
            ("one", "posthogrok", "house", "blue"),
            ("two", "washgrok", "blob", "black"),
            ("three", "Recap", "house", "gray"),
        ];
        blob(
            "sand.client.slice.account.fixture.roster.last-roster",
            json!({"schemaVersion":4,"value":{"rows":bots.iter().map(|(id,name,shape,color)| json!({"id":id,"name":name,"avatarShape":shape,"avatarColor":color})).collect::<Vec<_>>()}}),
        );
        for (id, _, _, _) in bots {
            blob(
                &format!("sand.client.slice.account.fixture.transcript.replicas.{id}"),
                json!({"schemaVersion":1,"value":{"persistedAt":100,"entries":[{"id":"message","kind":"message","role":"user","content":"Fixture prompt","timestampMs":100}]}}),
            );
        }
        let (dir, config) = fixture(SharingMode::Selected);
        super::super::history::discover_sources(
            &dir.path().join("history.db"),
            None,
            Some(vec![ai_hist::Source::GrokBot]),
            || false,
        )
        .unwrap();
        let store = super::super::history::open_read(&dir.path().join("history.db")).unwrap();
        let previews = rank_sessions(
            super::super::history::catalog(&store, ai_hist::SessionScope::All, 10).unwrap(),
            10,
            &store,
        )
        .into_iter()
        .map(Preview::from)
        .collect::<Vec<_>>();
        let preview = preview_response(&previews);
        for (listing, rows) in [
            ("preview", preview["sessions"].as_array().unwrap().clone()),
            (
                "catalog",
                catalog_session_rows(dir.path(), &config, 10).unwrap(),
            ),
            ("upload", session_rows(dir.path(), &config, 10).unwrap()),
            (
                "keyed upload",
                session_rows_selected_within(
                    dir.path(),
                    &config,
                    10,
                    delivery::SESSION_STATUS_BUDGET,
                    Some(
                        &bots
                            .iter()
                            .map(|(id, ..)| SessionIdentity {
                                source: "grok-bot".into(),
                                session_id: (*id).into(),
                            })
                            .collect::<Vec<_>>(),
                    ),
                )
                .unwrap(),
            ),
        ] {
            for (id, name, shape, color) in bots {
                let row = rows
                    .iter()
                    .find(|row| row["source"] == "grok-bot" && row["session_id"] == id)
                    .unwrap_or_else(|| {
                        panic!("missing Grok Bot fixture {id} from {listing} listing")
                    });
                assert_eq!(row["title"], name);
                assert_eq!(row["avatar"]["shape"], shape);
                assert_eq!(row["avatar"]["color"], color);
                assert!(row.get("raw_path").is_none());
            }
        }
    }

    #[test]
    fn every_listing_carries_the_originator() {
        let (dir, config) = fixture(SharingMode::Selected);
        delivery::test_evidence(&db(dir.path()).unwrap())
            .execute(
                "UPDATE sessions SET originator='claude-desktop' WHERE session_id='old'",
                [],
            )
            .unwrap();
        let store = super::super::history::open_read(&dir.path().join("history.db")).unwrap();
        let previews: Vec<Preview> = rank_sessions(
            super::super::history::catalog(&store, ai_hist::SessionScope::All, 10).unwrap(),
            10,
            &store,
        )
        .into_iter()
        .map(Preview::from)
        .collect();
        let old = [SessionIdentity {
            source: "claude".into(),
            session_id: "old".into(),
        }];
        for (listing, rows) in [
            (
                "preview",
                preview_response(&previews)["sessions"]
                    .as_array()
                    .unwrap()
                    .clone(),
            ),
            (
                "catalog",
                catalog_session_rows(dir.path(), &config, 10).unwrap(),
            ),
            ("upload", session_rows(dir.path(), &config, 10).unwrap()),
            (
                "keyed upload",
                session_rows_selected_within(
                    dir.path(),
                    &config,
                    10,
                    delivery::SESSION_STATUS_BUDGET,
                    Some(&old),
                )
                .unwrap(),
            ),
        ] {
            let row = |id: &str| rows.iter().find(|row| row["session_id"] == id);
            let old =
                row("old").unwrap_or_else(|| panic!("no claude row in the {listing} listing"));
            assert_eq!(old["originator"], "claude-desktop", "{listing}");
            if let Some(recent) = row("recent") {
                assert!(
                    recent.get("originator").is_none_or(Value::is_null),
                    "{listing}"
                );
            }
        }
    }

    #[test]
    fn catalog_titles_keep_legacy_fallbacks_when_missing_or_blank() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        for missing in [None, Some(" \n\t ")] {
            crate::history::delivery::test_evidence(&conn)
                .execute(
                    "UPDATE sessions SET title=?1 WHERE session_id='recent'",
                    [missing],
                )
                .unwrap();
            let store = super::super::history::open_read(&dir.path().join("history.db")).unwrap();
            let previews: Vec<Preview> = rank_sessions(
                super::super::history::catalog(&store, ai_hist::SessionScope::All, 10).unwrap(),
                10,
                &store,
            )
            .into_iter()
            .map(Preview::from)
            .collect();
            assert_eq!(
                preview_response(&previews)["sessions"][0]["title"],
                "Add tests"
            );
            assert_eq!(
                session_rows(dir.path(), &config, 10).unwrap()[0]["title"],
                "Add tests"
            );
        }
        crate::history::delivery::test_evidence(&conn).execute("UPDATE sessions SET first_prompt=NULL, last_assistant_text='Assistant fallback' WHERE session_id='recent'", []).unwrap();
        assert_eq!(
            session_rows(dir.path(), &config, 10).unwrap()[0]["title"],
            "Assistant fallback"
        );
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "UPDATE sessions SET last_assistant_text=NULL WHERE session_id='recent'",
                [],
            )
            .unwrap();
        assert_eq!(
            session_rows(dir.path(), &config, 10).unwrap()[0]["title"],
            "recent"
        );
    }
    pub(super) fn apply(
        dir: &Path,
        config: Config,
        mode: Option<SharingMode>,
        keys: &[&str],
        include: bool,
    ) -> Config {
        let conn = db(dir).unwrap();
        let keys: Vec<_> = keys.iter().map(|key| parse_key(key).unwrap()).collect();
        let plan = make_plan(&conn, dir, config, mode, &keys, include).unwrap();
        save_json(&dir.join("sharing-change.json"), &plan).unwrap();
        recover(dir).unwrap();
        read_config(dir).unwrap()
    }

    /// Deliver every prepared batch through the core API alone, leaving
    /// settled receipts in place for the compaction under test.
    pub(super) fn acknowledge_everything(conn: &Connection, job_id: &str) {
        // Also covers the 46k-session catalog fixture (200 records per batch).
        for _ in 0..1000 {
            let now = collector::now();
            let prepared = delivery::prepare_batch(conn, job_id, now).unwrap();
            if prepared.batch_id.is_none() {
                if prepared.bootstrap_complete && prepared.scanned_records == 0 {
                    return;
                }
                continue;
            }
            let claim = delivery::claim_batch(conn, job_id, "test", 30_000, &|| now)
                .unwrap()
                .unwrap();
            delivery::store_prepared_payload(
                conn,
                &claim.lease,
                &claim.batch.mapping_version,
                "application/json",
                "{}",
                &|| now,
            )
            .unwrap();
            let ack = delivery::DeliveryAcknowledgment {
                batch_id: claim.batch.batch_id.clone(),
                accepted_revision_ids: claim
                    .batch
                    .records
                    .iter()
                    .map(|record| record.revision_id.clone())
                    .collect(),
                unsupported_revision_ids: vec![],
                suppressed_revision_ids: vec![],
                rejected_revision_ids: vec![],
                isolation_frontier: vec![],
                acceptance_level: delivery::AcceptanceLevel::Durable,
            };
            delivery::acknowledge(conn, &claim.lease, &ack, &|| now).unwrap();
        }
        panic!("bounded fixture failed to drain");
    }

    /// Status carries no journal usage, and compaction releases settled
    /// receipts while pending batches stay queued.
    #[test]
    fn compact_releases_settled_receipts_and_keeps_pending_batches() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let settled: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM delivery_batches WHERE state='acknowledged'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(settled > 0);
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude','old','queued',1,'user','text','synthetic transcript line')",[]).unwrap();
        let pending = delivery::prepare_batch(&conn, &config.job_id, collector::now())
            .unwrap()
            .batch_id
            .unwrap();
        assert!(status_value(dir.path()).unwrap().get("retention").is_none());

        let compacted = compact_value(dir.path()).unwrap();
        assert_eq!(compacted["removed_records"], settled);
        assert!(compacted.get("retention").is_none());
        let remaining: Vec<String> = conn
            .prepare("SELECT id FROM delivery_batches")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(remaining, vec![pending]);
        assert_eq!(compact_value(dir.path()).unwrap()["removed_records"], 0);
    }

    /// Compaction is a user action against the database capture also writes.
    /// A source ingest holding the write lock for several seconds delays it;
    /// it does not abandon the pass with no count reported.
    #[test]
    fn compact_waits_out_a_writer_holding_the_lock_past_the_interactive_timeout() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let path = dir.path().join("history.db");
        let (locked, taken) = std::sync::mpsc::channel();
        let holding = std::thread::spawn(move || {
            let blocker = crate::history::delivery::open_db(&path).unwrap();
            blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
            locked.send(()).unwrap();
            // Longer than the interactive timeout, well inside the shared
            // busy policy's grace.
            std::thread::sleep(Duration::from_secs(6));
            blocker.execute_batch("ROLLBACK").unwrap();
        });
        taken.recv().unwrap();
        let compacted = compact_value(dir.path()).unwrap();
        holding.join().unwrap();
        assert_eq!(compacted["removed_records"], 1);
    }

    #[test]
    fn a_listed_install_includes_the_signed_in_profile() {
        let (dir, _) = fixture(SharingMode::Selected);
        let value = listed_install(dir.path()).unwrap();
        assert_eq!(value["account_email"], "person@example.com");
        assert_eq!(value["account_name"], "Example Person");
        assert_eq!(
            value["account_avatar_url"],
            "https://example.com/avatar.png"
        );
        assert_eq!(value["paused"], false);
        assert_eq!(value["upgrade_required"], false);
    }

    /// A store another build wrote, which this build cannot read, still lists
    /// the install: it is connected, whether or not its state can be read.
    #[test]
    fn an_install_whose_store_this_build_cannot_read_is_listed() {
        let (dir, _) = fixture(SharingMode::All);
        db(dir.path())
            .unwrap()
            .execute_batch("DROP TABLE delivery_jobs")
            .unwrap();
        let value = listed_install(dir.path()).unwrap();
        assert_eq!(value["workspace_id"], "workspace");
        assert_eq!(value["paused"], Value::Null);
    }

    #[test]
    fn an_install_a_newer_build_last_ran_requires_an_upgrade() {
        let (dir, _) = fixture(SharingMode::All);
        save_json(
            &dir.path().join("runtime.json"),
            &json!({"startup_id":"live","ready":true,"version":"999999.0.0"}),
        )
        .unwrap();
        let value = listed_install(dir.path()).unwrap();
        assert_eq!(value["upgrade_required"], true);
        assert_eq!(value["collector_version"], "999999.0.0");
    }

    /// Start never launches this build over a store a live newer build
    /// claims; a claim whose process exited refuses nothing.
    #[test]
    fn start_defers_only_to_a_live_newer_claim() {
        let (dir, _) = fixture(SharingMode::All);
        // Simulate the live claimant: the claim record plus the collector
        // lock it holds for its whole run.
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.path().join("collector.lock"))
            .unwrap();
        FileExt::lock_exclusive(&lock).unwrap();
        save_json(
            &dir.path().join("runtime.json"),
            &json!({"startup_id":"live","pid":std::process::id(),
                    "ready":true,"version":"999999.0.0"}),
        )
        .unwrap();
        // Defers to the running claimant: no second collector is launched, so
        // the claim record is left exactly as the claimant wrote it.
        start(dir.path(), true).unwrap();
        let claim = fs::read(dir.path().join("runtime.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&claim).unwrap()["startup_id"],
            "live"
        );
        // Once the claimant lets go, its record is just a record.
        FileExt::unlock(&lock).unwrap();
        assert!(!collector::newer_build_live(dir.path()));
    }

    #[test]
    fn an_install_with_a_newer_config_format_is_listed_by_identity() {
        let (dir, _) = fixture(SharingMode::All);
        let path = dir.path().join("config.json");
        let mut config: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        config["version"] = json!(super::super::CONFIG_VERSION + 1);
        config.as_object_mut().unwrap().remove("job_id");
        save_json(&path, &config).unwrap();
        let value = listed_install(dir.path()).unwrap();
        assert_eq!(value["site_url"], "https://agentrelay.com");
        assert_eq!(value["account_id"], "account");
        assert_eq!(value["workspace_id"], "workspace");
        assert_eq!(value["upgrade_required"], true);
        assert_eq!(value["paused"], Value::Null);

        // A config in this build's own format that fails to read is damage,
        // not an install.
        config["version"] = json!(super::super::CONFIG_VERSION);
        save_json(&path, &config).unwrap();
        assert!(listed_install(dir.path()).is_none());
    }

    /// A session whose only evidence is a tool call or a connector
    /// observation is one the status counts, so it is one a user can select.
    #[test]
    fn a_session_known_only_from_tool_calls_or_observations_can_be_included() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO tool_calls(source,session_id,tool_use_id,name,args_json) VALUES ('claude','tool-only','tool','Edit','{}')", []).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_observations(source,session_id,location,connector_id,connector_instance,raw_locator,source_stamp,updated_ms) VALUES ('codex','observed-only','remote','fixture','account','fixture://observed','v1',1)", []).unwrap();
        let before = status_value(dir.path()).unwrap();
        let keys = ["claude:tool-only", "codex:observed-only"];
        let config = apply(dir.path(), config, None, &keys, true);
        for key in keys {
            let identity = parse_key(key).unwrap();
            assert!(
                delivery::job_session_included(&conn, &config.job_id, &identity).unwrap(),
                "{key}"
            );
        }
        let after = status_value(dir.path()).unwrap();
        assert_eq!(after["sessions"]["total"], before["sessions"]["total"]);
        assert_eq!(after["sessions"]["shared"], 2);

        // Evidence under an empty session id or an empty source names no
        // session: it is neither counted nor selectable.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO tool_calls(source,session_id,tool_use_id,name,args_json) VALUES ('claude','','orphan','Edit','{}'),('','sourceless','orphan','Edit','{}')", []).unwrap();
        for key in [":sourceless", "claude:"] {
            // The key parser refuses an empty half before the store is asked;
            // the store refuses it too.
            assert!(parse_key(key).is_err());
        }
        for identity in [
            SessionIdentity {
                source: "".into(),
                session_id: "sourceless".into(),
            },
            SessionIdentity {
                source: "claude".into(),
                session_id: "".into(),
            },
        ] {
            assert!(!delivery::has_session(&conn, &identity).unwrap());
            assert!(validate_identities(&conn, &[identity]).is_err());
        }
        assert!(delivery::session_identities(&conn)
            .unwrap()
            .iter()
            .all(|identity| !identity.source.is_empty() && !identity.session_id.is_empty()));
        assert_eq!(
            status_value(dir.path()).unwrap()["sessions"]["total"],
            after["sessions"]["total"]
        );
    }

    #[test]
    fn selected_status_counts_only_known_members_not_globally_excluded() {
        for fresh in [true, false] {
            let (dir, mut config) = fixture(if fresh {
                SharingMode::All
            } else {
                SharingMode::Selected
            });
            let conn = db(dir.path()).unwrap();
            if fresh {
                let old = delivery::status(&conn, &config.job_id).unwrap();
                delivery::cancel_job(&conn, &config.job_id).unwrap();
                config.job_id = delivery::create_session_job(&conn, &old.config, collector::now())
                    .unwrap()
                    .job_id;
                config.sharing_mode = Some(SharingMode::Selected);
                config.include_existing = false;
                save_json(&dir.path().join("config.json"), &config).unwrap();
            }
            config = apply(dir.path(), config, None, &["claude:old"], true);
            crate::history::delivery::test_evidence(&conn)
                .execute(
                    "INSERT INTO sessions(source,session_id) VALUES ('codex','private-discovery')",
                    [],
                )
                .unwrap();
            delivery::set_job_session(
                &conn,
                &config.job_id,
                &parse_key("claude:not-in-catalog").unwrap(),
                true,
            )
            .unwrap();
            assert_eq!(
                status_value(dir.path()).unwrap()["sessions"],
                json!({"total":3,"shared":1,"excluded":2})
            );
            let rows = session_rows(dir.path(), &config, 500).unwrap();
            assert_eq!(rows.iter().filter(|r| r["included"] == true).count(), 1);
            delivery::set_session_excluded(&conn, &parse_key("claude:old").unwrap(), true).unwrap();
            assert_eq!(
                status_value(dir.path()).unwrap()["sessions"],
                json!({"total":3,"shared":0,"excluded":3})
            );
            assert!(session_rows(dir.path(), &config, 500)
                .unwrap()
                .iter()
                .all(|r| r["included"] == false));
        }
    }

    #[test]
    fn status_policy_revision_observes_equal_count_swaps_and_idempotent_exclusions() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["codex:recent"], true);
        let conn = db(dir.path()).unwrap();
        let old = parse_key("claude:old").unwrap();
        let recent = parse_key("codex:recent").unwrap();
        delivery::set_session_excluded(&conn, &old, true).unwrap();
        let before = status_value(dir.path()).unwrap();
        delivery::include_job_session(&conn, &config.job_id, &old).unwrap();
        delivery::set_session_excluded(&conn, &recent, true).unwrap();
        let after = status_value(dir.path()).unwrap();
        assert_eq!(before["sharing_mode"], after["sharing_mode"]);
        assert_eq!(before["sessions"], after["sessions"]);
        let revision = after["upload_policy_revision"].as_i64().unwrap();
        assert!(revision > before["upload_policy_revision"].as_i64().unwrap());
        assert_eq!(revision, delivery::policy_revision(&conn).unwrap());
        delivery::set_session_excluded(&conn, &recent, true).unwrap();
        assert_eq!(
            status_value(dir.path()).unwrap()["upload_policy_revision"],
            revision
        );
    }

    #[test]
    fn status_keeps_exclusion_counts_for_all_new_and_legacy_jobs() {
        for mode in [SharingMode::All, SharingMode::New, SharingMode::Selected] {
            let (dir, config) = fixture(mode);
            let conn = db(dir.path()).unwrap();
            assert!(!delivery::is_session_job(&conn, &config.job_id).unwrap());
            let shared = if mode == SharingMode::All { 2 } else { 0 };
            assert_eq!(
                status_value(dir.path()).unwrap()["sessions"],
                json!({"total":2,"shared":shared,"excluded":2-shared})
            );
        }
    }

    #[test]
    fn scoped_control_does_not_rebuild_catalog_exclusions_or_other_backfills() {
        for count in [100, 10_000, 50_000] {
            let (dir, mut config) = fixture(SharingMode::Selected);
            let conn = db(dir.path()).unwrap();
            let old = delivery::status(&conn, &config.job_id).unwrap();
            delivery::cancel_job(&conn, &config.job_id).unwrap();
            crate::history::delivery::test_evidence(&conn).execute("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<?1) INSERT INTO sessions(source,session_id) SELECT 'codex','unrelated-'||x FROM n",[count]).unwrap();
            crate::history::delivery::test_evidence(&conn)
                .execute(
                    "INSERT INTO sessions(source,session_id) VALUES ('claude','last')",
                    [],
                )
                .unwrap();
            config.job_id = delivery::create_session_job(&conn, &old.config, collector::now())
                .unwrap()
                .job_id;
            save_json(&dir.path().join("config.json"), &config).unwrap();
            let started = std::time::Instant::now();
            config = apply(dir.path(), config, None, &["claude:old"], true);
            let a = delivery::status(&conn, &config.job_id).unwrap();
            let pending = delivery::prepare_batch(&conn, &config.job_id, collector::now())
                .unwrap()
                .batch_id
                .unwrap();
            config = apply(dir.path(), config, None, &["claude:last"], true);
            assert_eq!(config.job_id, a.job_id);
            assert_eq!(
                delivery::prepare_batch(&conn, &config.job_id, collector::now())
                    .unwrap()
                    .batch_id,
                Some(pending)
            );
            let before = conn
                .query_row("SELECT count(*) FROM delivery_exclusions", [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap();
            change(dir.path(), None, &["claude:old".into()], true).unwrap();
            assert_eq!(
                delivery::job_sessions(&conn, &config.job_id).unwrap().len(),
                2
            );
            assert_eq!(
                conn.query_row("SELECT count(*) FROM delivery_exclusions", [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                before
            );
            assert_eq!(before, 1); // only the fixture's legacy unselected codex row
            eprintln!("probe-selected unrelated={count} two_inclusions_repeat_ms={:.3} exclusions={before}",started.elapsed().as_secs_f64()*1000.);
        }
    }

    #[test]
    fn repeated_include_rebaselines_a_globally_excluded_member() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        let identity = parse_key("claude:old").unwrap();
        let member = || {
            conn.query_row("SELECT id,cursor,bootstrap_done FROM delivery_session_members WHERE job_id=? AND source='claude' AND session_id='old'", [&config.job_id], |r| Ok((r.get::<_,String>(0)?, r.get::<_,i64>(1)?, r.get::<_,bool>(2)?))).unwrap()
        };
        acknowledge_everything(&conn, &config.job_id);
        let (original, _, backfilled) = member();
        assert!(backfilled);
        delivery::set_session_excluded(&conn, &identity, true).unwrap();
        change(dir.path(), None, &["claude:old".into()], true).unwrap();
        assert!(delivery::job_session_included(&conn, &config.job_id, &identity).unwrap());
        assert!(!excluded(&conn).unwrap().contains(&identity));
        // A new membership whose backfill starts from the feed's start.
        let (rebaselined, cursor, backfilled) = member();
        assert_ne!(rebaselined, original);
        assert_eq!(cursor, 0);
        assert!(!backfilled);
        assert!(!dir.path().join("sharing-change.json").exists());
    }

    #[test]
    fn partial_member_intent_replay_keeps_same_job_and_selected_privacy() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        let plan = make_plan(
            &conn,
            dir.path(),
            config.clone(),
            None,
            &[parse_key("codex:recent").unwrap()],
            true,
        )
        .unwrap();
        save_json(&dir.path().join("sharing-change.json"), &plan).unwrap();
        delivery::set_session_excluded(&conn, &parse_key("codex:recent").unwrap(), false).unwrap();
        delivery::set_job_session(
            &conn,
            &config.job_id,
            &parse_key("codex:recent").unwrap(),
            true,
        )
        .unwrap();
        change(dir.path(), None, &["codex:recent".into()], true).unwrap();
        assert_eq!(read_config(dir.path()).unwrap().job_id, config.job_id);
        assert_eq!(selected(dir.path()).unwrap().len(), 2);
        assert_eq!(
            delivery::job_sessions(&conn, &config.job_id).unwrap().len(),
            2
        );
        assert!(!dir.path().join("sharing-change.json").exists());
    }
    #[test]
    fn paused_capture_contention_is_not_an_offline_failure() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        delivery::pause_job(&conn, &config.job_id).unwrap();
        let sync_lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.path().join("history.db.sync.lock"))
            .unwrap();
        sync_lock.lock_exclusive().unwrap();
        collector::cycle(dir.path(), &config).unwrap();
        assert_eq!(
            delivery::status(&conn, &config.job_id).unwrap().state,
            "paused"
        );
    }

    #[test]
    fn bridge_validation_errors_are_safe_and_actionable() {
        for key in ["private-input", ":id", "codex:"] {
            let error = parse_key(key).unwrap_err();
            let safe = error.downcast_ref::<super::super::UserError>().unwrap();
            assert!(safe.to_string().contains("SOURCE:ID"));
            assert!(!safe.to_string().contains("private-input"));
        }
        let (dir, _) = fixture(SharingMode::Selected);
        let error = change(dir.path(), None, &["codex:private-missing".into()], true).unwrap_err();
        let safe = error.downcast_ref::<super::super::UserError>().unwrap();
        assert!(safe.to_string().contains("Unknown session"));
        assert!(!safe.to_string().contains("private-missing"));
        // Pause works even while a sharing update is pending, including one
        // this build cannot read (customer-success #12).
        save_json(&dir.path().join("sharing-change.json"), &json!({})).unwrap();
        assert_eq!(pause(dir.path(), true).unwrap()["paused"], true);
        let config = read_config(dir.path()).unwrap();
        assert_eq!(
            delivery::status(&db(dir.path()).unwrap(), &config.job_id).unwrap().state,
            "paused"
        );
    }

    #[test]
    fn every_desktop_command_accepts_json_and_target_flags() {
        let target = ["--account", "account", "--workspace", "workspace", "--json"];
        for name in [
            "start",
            "status",
            "pause",
            "resume",
            "retry",
            "disconnect",
            "compact",
        ] {
            assert!(
                super::super::Cli::try_parse_from([vec!["probe", name], target.to_vec()].concat())
                    .is_ok(),
                "{name}"
            );
        }
        for action in ["include", "exclude"] {
            assert!(super::super::Cli::try_parse_from(
                [
                    vec!["probe", "sessions", action, "--session", "codex:a:b"],
                    target.to_vec()
                ]
                .concat()
            )
            .is_ok());
        }
        assert!(super::super::Cli::try_parse_from(
            [
                vec!["probe", "sessions", "list", "--limit", "1000"],
                target.to_vec()
            ]
            .concat()
        )
        .is_ok());
        assert!(super::super::Cli::try_parse_from(
            [
                vec!["probe", "sharing", "set", "--mode", "selected"],
                target.to_vec()
            ]
            .concat()
        )
        .is_ok());
        assert!(super::super::Cli::try_parse_from(["probe", "installs", "--json"]).is_ok());
        assert!(super::super::Cli::try_parse_from(["probe", "reclaim", "--json"]).is_ok());
        for other in ["--include-existing", "--new-sessions-only"] {
            assert!(super::super::Cli::try_parse_from([
                "probe",
                "cloud",
                "install",
                "--selected-sessions-only",
                other
            ])
            .is_err());
        }
    }
    #[test]
    fn selected_mode_withholds_new_discoveries_but_keeps_explicit_choices() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id) VALUES ('codex','later')",
                [],
            )
            .unwrap();
        enforce_selection(dir.path(), &config).unwrap();
        let withheld = excluded(&conn).unwrap();
        assert!(!delivery::job_session_included(
            &conn,
            &config.job_id,
            &parse_key("codex:later").unwrap()
        )
        .unwrap());
        assert!(!withheld.contains(&parse_key("claude:old").unwrap()));
        assert_eq!(
            selected(dir.path()).unwrap(),
            vec![parse_key("claude:old").unwrap()]
        );
    }

    /// relayhistory 0.49 replaced OpenClaw's per-window sessions
    /// (`main:<window>`) with one per conversation (`main:main`). Here the
    /// sweep has already run: the window rows retired and the conversations
    /// carry one marker per window.
    fn openclaw_after_upgrade_sweep(conn: &Connection) {
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "DELETE FROM sessions WHERE source='openclaw' AND session_id<>'main:kept'",
                [],
            )
            .unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id) VALUES ('openclaw','main:main'),('openclaw','main:cron:job')",
            [],
        )
        .unwrap();
        for (conversation, window) in [
            ("main:main", "w1"),
            ("main:main", "w2"),
            ("main:main", "kept"),
            ("main:cron:job", "c1"),
            ("main:cron:job", "c2"),
        ] {
            crate::history::delivery::test_evidence(&conn).execute(
                "INSERT INTO session_markers(source,session_id,marker_uid,kind) VALUES ('openclaw',?,?,'session_metadata')",
                rusqlite::params![conversation, format!("session:{window}")],
            )
            .unwrap();
        }
    }

    #[test]
    fn openclaw_conversations_inherit_their_windows_choices_in_selected_mode() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id) VALUES ('openclaw','main:w1'),('openclaw','main:w2'),('openclaw','main:c1'),('openclaw','main:c2'),('openclaw','main:kept')",
            [],
        )
        .unwrap();
        // w1 selected; w2 and c1 withheld by the selected-mode baseline;
        // c2 deleted from the cloud; `main:kept` (a legacy transcript still
        // recorded on its own) selected.
        let config = apply(
            dir.path(),
            config,
            None,
            &["openclaw:main:w1", "openclaw:main:kept"],
            true,
        );
        for window in ["main:w2", "main:c1", "main:c2"] {
            delivery::set_session_excluded(
                &conn,
                &parse_key(&format!("openclaw:{window}")).unwrap(),
                true,
            )
            .unwrap();
        }
        let deleted = HashMap::from([(
            "openclaw:main:c2".to_string(),
            vec![parse_key("openclaw:main:c2").unwrap()],
        )]);
        save_json(&dir.path().join("deleted-uploads.json"), &deleted).unwrap();
        openclaw_after_upgrade_sweep(&conn);

        super::openclaw_upgrade::migrate_with(dir.path(), true, || Ok(())).unwrap();
        enforce_selection(dir.path(), &config).unwrap();

        let id = |key: &str| parse_key(key).unwrap();
        let included =
            |key: &str| delivery::job_session_included(&conn, &config.job_id, &id(key)).unwrap();
        let withheld = excluded(&conn).unwrap();
        // The selected window's conversation is shared despite the baseline
        // that withheld its other window.
        assert!(included("openclaw:main:main"));
        assert!(!withheld.contains(&id("openclaw:main:main")));
        assert!(selected(dir.path())
            .unwrap()
            .contains(&id("openclaw:main:main")));
        // A deleted window withholds its whole conversation.
        assert!(!included("openclaw:main:cron:job"));
        assert!(withheld.contains(&id("openclaw:main:cron:job")));
        assert!(deleted_uploads(dir.path()).unwrap()["openclaw:main:c2"]
            .contains(&id("openclaw:main:cron:job")));
        // The old IDs stay members, so their deletion records are sent, and
        // targeted capture passes over them; a recorded ID keeps its own.
        assert!(included("openclaw:main:w1"));
        assert!(included("openclaw:main:kept"));
        let members = ["w1", "c2", "kept", "main"].map(|w| id(&format!("openclaw:main:{w}")));
        assert_eq!(
            super::openclaw_upgrade::hydratable(dir.path(), members.to_vec()),
            vec![id("openclaw:main:kept"), id("openclaw:main:main")]
        );
        // Once per install: a later pass neither sweeps nor changes anything.
        super::openclaw_upgrade::migrate_with(dir.path(), true, || panic!("swept again")).unwrap();
    }

    #[test]
    fn openclaw_upgrade_withholds_an_excluded_windows_conversation_and_outlasts_a_broken_store() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id) VALUES ('openclaw','main:w2')",
                [],
            )
            .unwrap();
        let config = apply(dir.path(), config, None, &["openclaw:main:w2"], false);
        openclaw_after_upgrade_sweep(&conn);
        let broken = || Err(anyhow::anyhow!("unreadable OpenClaw store"));
        for _ in 1..3 {
            assert!(super::openclaw_upgrade::migrate_with(dir.path(), false, broken).is_err());
            assert!(!excluded(&conn)
                .unwrap()
                .contains(&parse_key("openclaw:main:main").unwrap()));
        }
        // The third failure carries over from what the store already holds.
        super::openclaw_upgrade::migrate_with(dir.path(), false, broken).unwrap();
        enforce_selection(dir.path(), &config).unwrap();
        let withheld = excluded(&conn).unwrap();
        assert!(withheld.contains(&parse_key("openclaw:main:main").unwrap()));
        assert!(withheld.contains(&parse_key("openclaw:main:w2").unwrap()));
        assert!(!withheld.contains(&parse_key("openclaw:main:cron:job").unwrap()));
    }

    #[test]
    fn a_preselected_grok_subagent_without_a_parent_stops_uploading_when_identified() {
        let Some(home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::a_preselected_grok_subagent_without_a_parent_stops_uploading_when_identified",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) \
             VALUES('grok','root','Parent work',20),('grok','child','Agent work',30)",
                [],
            )
            .unwrap();
        let child = parse_key("grok:child").unwrap();
        let root = parse_key("grok:root").unwrap();
        let config = apply(dir.path(), config, None, &["grok:child"], true);
        assert!(!delivery::native_grok_subagent(&conn, &child).unwrap());
        assert_eq!(selected(dir.path()).unwrap(), [child.clone()]);
        assert_eq!(
            delivery::job_selected_sessions(&conn, &config.job_id).unwrap(),
            [child.clone()]
        );
        // A batch prepared before the summary arrived must be fenced too.
        assert!(
            delivery::prepare_batch(&conn, &config.job_id, collector::now())
                .unwrap()
                .batch_id
                .is_some()
        );

        let provider_session = home.join(".grok/sessions/%2Fwork%2Fapp/child");
        fs::create_dir_all(&provider_session).unwrap();
        fs::write(
            provider_session.join("summary.json"),
            serde_json::json!({
                "info": {"id": "child", "cwd": "/work/app"},
                "session_kind": "subagent",
                "created_at": "2026-10-11T09:00:00.000Z",
                "updated_at": "2026-10-11T09:08:00.000Z"
            })
            .to_string(),
        )
        .unwrap();
        fs::write(provider_session.join("chat_history.jsonl"), "").unwrap();

        // Every selected-mode delivery calls this before claiming a batch.
        enforce_selection(dir.path(), &config).unwrap();
        assert!(delivery::native_grok_subagent(&conn, &child).unwrap());
        let rows = session_rows(dir.path(), &config, 500).unwrap();
        assert!(rows.iter().any(|row| row["session_id"] == "root"));
        assert!(!rows.iter().any(|row| row["session_id"] == "child"));
        assert!(selected(dir.path()).unwrap().is_empty());
        assert!(delivery::job_selected_sessions(&conn, &config.job_id)
            .unwrap()
            .is_empty());
        assert!(delivery::job_sessions(&conn, &config.job_id)
            .unwrap()
            .is_empty());
        assert!(
            delivery::claim_batch(&conn, &config.job_id, "worker", 30_000, &collector::now,)
                .unwrap()
                .is_none()
        );
        let error = make_plan(
            &conn,
            dir.path(),
            config.clone(),
            None,
            &[child.clone()],
            true,
        )
        .err()
        .unwrap()
        .to_string();
        assert!(error.contains("Grok subagent"), "{error}");

        // If a parent is later observed and selected, the child can still
        // travel with that parent, never as a separate selection.
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) \
             VALUES('grok','root','child-edge','child','delegated','observed','test',1,1)",
            [],
        )
        .unwrap();
        let config = apply(dir.path(), config, None, &["grok:root"], true);
        assert_eq!(selected(dir.path()).unwrap(), [root.clone()]);
        assert_eq!(
            delivery::job_selected_sessions(&conn, &config.job_id).unwrap(),
            [root]
        );
        assert!(delivery::job_delegated_sessions(&conn, &config.job_id)
            .unwrap()
            .contains(&child));
    }

    #[test]
    fn unreadable_grok_summary_blocks_delivery_until_a_retry_classifies_the_child() {
        let Some(home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::unreadable_grok_summary_blocks_delivery_until_a_retry_classifies_the_child",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('grok','child','Agent work',30)",
            [],
        )
        .unwrap();
        let child = parse_key("grok:child").unwrap();
        let config = apply(dir.path(), config, None, &["grok:child"], true);
        assert!(
            delivery::prepare_batch(&conn, &config.job_id, collector::now())
                .unwrap()
                .batch_id
                .is_some()
        );

        let provider_session = home.join(".grok/sessions/%2Fwork%2Fapp/child");
        fs::create_dir_all(&provider_session).unwrap();
        fs::write(provider_session.join("summary.json"), "{broken").unwrap();
        fs::write(provider_session.join("chat_history.jsonl"), "").unwrap();
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "UPDATE sessions SET raw_path=?1 WHERE source='grok' AND session_id='child'",
                [provider_session
                    .join("chat_history.jsonl")
                    .to_string_lossy()
                    .as_ref()],
            )
            .unwrap();
        let error = enforce_selection(dir.path(), &config)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unreadable"), "{error}");
        assert_eq!(selected(dir.path()).unwrap(), [child.clone()]);
        assert!(delivery::job_session_included(&conn, &config.job_id, &child).unwrap());

        fs::write(
            provider_session.join("summary.json"),
            serde_json::json!({
                "info": {"id": "child", "cwd": "/work/app"},
                "session_kind": "subagent",
                "created_at": "2026-10-11T09:00:00.000Z",
                "updated_at": "2026-10-11T09:08:00.000Z"
            })
            .to_string(),
        )
        .unwrap();
        enforce_selection(dir.path(), &config).unwrap();
        assert!(selected(dir.path()).unwrap().is_empty());
        assert!(!delivery::job_session_included(&conn, &config.job_id, &child).unwrap());
        assert!(
            delivery::claim_batch(&conn, &config.job_id, "worker", 30_000, &collector::now,)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn unrelated_broken_grok_summary_does_not_block_a_selected_root() {
        let Some(home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::unrelated_broken_grok_summary_does_not_block_a_selected_root",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::Selected);
        let root_session = home.join(".grok/sessions/%2Fwork%2Fapp/root");
        fs::create_dir_all(&root_session).unwrap();
        fs::write(
            root_session.join("summary.json"),
            serde_json::json!({
                "info": {"id": "root", "cwd": "/work/app"},
                "created_at": "2026-10-11T09:00:00.000Z",
                "updated_at": "2026-10-11T09:08:00.000Z"
            })
            .to_string(),
        )
        .unwrap();
        fs::write(root_session.join("chat_history.jsonl"), "").unwrap();
        super::super::history::discover_sources(
            &dir.path().join("history.db"),
            None,
            Some(vec![ai_hist::Source::Grok]),
            || false,
        )
        .unwrap();
        let conn = db(dir.path()).unwrap();
        let root = parse_key("grok:root").unwrap();
        assert_eq!(
            super::super::history::raw_paths(
                &super::super::history::open_read(&dir.path().join("history.db")).unwrap(),
                &[ai_hist::SessionRef::id(ai_hist::Source::Grok, "root")]
            )
            .unwrap(),
            [Some(root_session.join("chat_history.jsonl"))]
        );
        let config = apply(dir.path(), config, None, &["grok:root"], true);
        let broken = home.join(".grok/sessions/%2Fwork%2Fapp/unrelated");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("summary.json"), "{broken").unwrap();
        fs::write(broken.join("chat_history.jsonl"), "").unwrap();

        enforce_selection(dir.path(), &config).unwrap();
        assert_eq!(selected(dir.path()).unwrap(), [root.clone()]);
        assert!(delivery::job_session_included(&conn, &config.job_id, &root).unwrap());
    }
    #[test]
    fn drain_rechecks_selected_mode_after_a_failed_capture() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id) VALUES ('codex','discovered')",
                [],
            )
            .unwrap();
        assert!(!excluded(&conn)
            .unwrap()
            .contains(&parse_key("codex:discovered").unwrap()));
        // No destination credentials are installed in this fixture. Selection
        // must be enforced before the drain reaches any transport setup.
        let _ = collector::deliver_captured(dir.path(), &config, false);
        assert!(delivery::is_session_job(&conn, &config.job_id).unwrap());
        assert!(!delivery::job_session_included(
            &conn,
            &config.job_id,
            &parse_key("codex:discovered").unwrap()
        )
        .unwrap());
    }
    #[test]
    fn including_a_session_adopts_in_place_and_preserves_pause() {
        let (dir, config) = fixture(SharingMode::Selected);
        let old = config.job_id.clone();
        let conn = db(dir.path()).unwrap();
        delivery::pause_job(&conn, &old).unwrap();
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        assert_eq!(config.job_id, old);
        assert!(delivery::is_session_job(&conn, &old).unwrap());
        assert_eq!(
            delivery::status(&conn, &config.job_id).unwrap().state,
            "paused"
        );
        // Paused delivery must not try to load credentials or contact a service.
        collector::deliver_captured(dir.path(), &config, false).unwrap();
        let rows = session_rows(dir.path(), &config, 500).unwrap();
        assert_eq!(
            rows.iter().find(|r| r["session_id"] == "old").unwrap()["included"],
            true
        );
    }
    #[test]
    fn mode_changes_and_exclusions_survive_restart() {
        let (dir, config) = fixture(SharingMode::All);
        let config = apply(dir.path(), config, Some(SharingMode::New), &[], true);
        assert_eq!(excluded(&db(dir.path()).unwrap()).unwrap().len(), 2);
        let config = apply(
            dir.path(),
            config,
            None,
            &["claude:old", "codex:recent"],
            true,
        );
        assert!(excluded(&db(dir.path()).unwrap()).unwrap().is_empty());
        let config = apply(dir.path(), config, None, &["claude:old"], false);
        let config = apply(dir.path(), config, Some(SharingMode::Selected), &[], true);
        assert_eq!(
            selected(dir.path()).unwrap(),
            vec![parse_key("codex:recent").unwrap()]
        );
        assert_eq!(excluded(&db(dir.path()).unwrap()).unwrap().len(), 1);
        let config = apply(dir.path(), config, Some(SharingMode::All), &[], true);
        assert_eq!(excluded(&db(dir.path()).unwrap()).unwrap(), HashSet::from([parse_key("claude:old").unwrap()]));
        assert_eq!(mode(&config), SharingMode::All);
    }
    #[test]
    fn reapplying_the_current_mode_keeps_the_generation_and_cursor() {
        let Some(_home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::reapplying_the_current_mode_keeps_the_generation_and_cursor",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::New);
        let conn = db(dir.path()).unwrap();
        // A session that started after the baseline, uploaded in full.
        delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('codex','later','Ship it',30)",
                [],
            )
            .unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let caught_up = delivery::status(&conn, &config.job_id).unwrap();
        assert!(caught_up.acknowledged_cursor > 0, "the job is caught up");
        let unchanged = |config_before: &[u8]| {
            let jobs = delivery::list_jobs(&conn).unwrap();
            assert_eq!(jobs.len(), 1, "no new delivery job");
            let now = delivery::status(&conn, &config.job_id).unwrap();
            assert_eq!(now.state, "active");
            assert_eq!(now.generation, caught_up.generation);
            assert_eq!(now.journal_cursor, caught_up.journal_cursor);
            assert_eq!(now.acknowledged_cursor, caught_up.acknowledged_cursor);
            assert_eq!(
                fs::read(dir.path().join("config.json")).unwrap(),
                config_before
            );
            assert!(!dir.path().join("sharing-change.json").exists());
        };
        let config_before = fs::read(dir.path().join("config.json")).unwrap();
        // The person choosing New again.
        change(dir.path(), Some(SharingMode::New), &[], true).unwrap();
        unchanged(&config_before);
        // The operator policy enforcing New while its cached mode is None
        // re-applies it on every tick: `sharing set --mode new` runs this.
        change(dir.path(), Some(SharingMode::New), &[], true).unwrap();
        change(dir.path(), Some(SharingMode::New), &[], true).unwrap();
        unchanged(&config_before);

        // A real widening restarts in a new generation from the first revision.
        change(dir.path(), Some(SharingMode::All), &[], true).unwrap();
        let widened = read_config(dir.path()).unwrap();
        assert_eq!(mode(&widened), SharingMode::All);
        assert_ne!(widened.job_id, config.job_id);
        assert_eq!(
            delivery::status(&conn, &config.job_id).unwrap().state,
            "cancelled"
        );
        let fresh = delivery::status(&conn, &widened.job_id).unwrap();
        assert_ne!(fresh.generation, caught_up.generation);
        assert_eq!(fresh.journal_cursor, 0);
        assert_eq!(fresh.acknowledged_cursor, 0);
    }

    /// Setting a mode is a choice even when it is the mode already applied,
    /// and a config written before the flag existed counts as chosen.
    #[test]
    fn sharing_set_clears_unchosen_even_when_the_mode_is_unchanged() {
        let Some(_home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::sharing_set_clears_unchosen_even_when_the_mode_is_unchanged",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::Selected);
        let saved = fs::read_to_string(dir.path().join("config.json")).unwrap();
        assert!(
            !saved.contains("sharing_unchosen"),
            "written only when true"
        );
        assert_eq!(
            sharing_entry(dir.path(), &config)["sharing_unchosen"],
            false
        );
        let unchosen = Config {
            sharing_unchosen: true,
            ..config
        };
        save_json(&dir.path().join("config.json"), &unchosen).unwrap();
        assert_eq!(
            sharing_entry(dir.path(), &unchosen)["sharing_unchosen"],
            true
        );
        change(dir.path(), Some(SharingMode::Selected), &[], true).unwrap();
        let chosen = read_config(dir.path()).unwrap();
        assert!(!chosen.sharing_unchosen);
        assert_eq!(chosen.job_id, unchosen.job_id, "nothing else changed");
        assert_eq!(mode(&chosen), SharingMode::Selected);
    }
    /// A change to another mode is the person's choice too: the flag is saved
    /// cleared with the change itself.
    #[test]
    fn sharing_set_to_another_mode_clears_unchosen() {
        let Some(_home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::sharing_set_to_another_mode_clears_unchosen",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::Selected);
        let unchosen = Config {
            sharing_unchosen: true,
            ..config
        };
        save_json(&dir.path().join("config.json"), &unchosen).unwrap();
        change(dir.path(), Some(SharingMode::New), &[], true).unwrap();
        let chosen = read_config(dir.path()).unwrap();
        assert_eq!(mode(&chosen), SharingMode::New);
        assert!(!chosen.sharing_unchosen);
    }
    /// A sharing change that fails never applied, so the install still counts
    /// as unchosen on disk.
    #[test]
    fn a_failed_sharing_set_keeps_unchosen() {
        let Some(_home) = crate::history::probe::live::tests::isolated_home(
            "history::probe::bridge::tests::a_failed_sharing_set_keeps_unchosen",
        ) else {
            return;
        };
        let (dir, config) = fixture(SharingMode::Selected);
        // A job the database does not know fails the plan.
        let unchosen = Config {
            sharing_unchosen: true,
            job_id: "missing".into(),
            ..config
        };
        save_json(&dir.path().join("config.json"), &unchosen).unwrap();
        for requested in [SharingMode::Selected, SharingMode::New] {
            change(dir.path(), Some(requested), &[], true).unwrap_err();
            assert!(
                read_config(dir.path()).unwrap().sharing_unchosen,
                "{requested:?}"
            );
            assert!(!dir.path().join("sharing-change.json").exists());
        }
    }
    #[test]
    fn reapplying_all_with_cloud_deleted_sessions_is_not_already_applied() {
        let (dir, config) = fixture(SharingMode::All);
        let applied = || {
            let requested = Some(SharingMode::All);
            sharing_plan::already_applied(dir.path(), &config, &[], &[], requested, true).unwrap()
        };
        assert!(applied(), "nothing waits to be restored");
        let deleted = HashMap::from([(
            "codex:gone".to_string(),
            vec![parse_key("codex:gone").unwrap()],
        )]);
        save_json(&dir.path().join("deleted-uploads.json"), &deleted).unwrap();
        assert!(!applied(), "the restore needs the normal path");
    }
    #[test]
    fn reapplying_the_mode_of_a_cancelled_job_creates_a_new_job() {
        let (dir, config) = fixture(SharingMode::New);
        let conn = db(dir.path()).unwrap();
        delivery::cancel_job(&conn, &config.job_id).unwrap();
        change(dir.path(), Some(SharingMode::New), &[], true).unwrap();
        let after = read_config(dir.path()).unwrap();
        assert_ne!(after.job_id, config.job_id);
        assert_eq!(
            delivery::status(&conn, &after.job_id).unwrap().state,
            "active"
        );
    }
    #[test]
    fn interrupted_regeneration_replays_without_widening_selection() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        let plan = make_plan(
            &conn,
            dir.path(),
            config.clone(),
            Some(SharingMode::Selected),
            &[],
            true,
        )
        .unwrap();
        save_json(&dir.path().join("sharing-change.json"), &plan).unwrap();
        delivery::cancel_job(&conn, &config.job_id).unwrap();
        // Simulate interruption after cancellation, and again after new-job
        // creation/config commit but before removing the durable intent.
        recover(dir.path()).unwrap();
        save_json(&dir.path().join("sharing-change.json"), &plan).unwrap();
        recover(dir.path()).unwrap();
        let config = read_config(dir.path()).unwrap();
        assert_eq!(mode(&config), SharingMode::Selected);
        assert_eq!(excluded(&conn).unwrap().len(), 2);
        assert_eq!(
            delivery::list_jobs(&conn)
                .unwrap()
                .iter()
                .filter(|j| j.state != "cancelled")
                .count(),
            1
        );
        assert!(!dir.path().join("sharing-change.json").exists());
    }
    #[test]
    fn restart_replays_pending_change_before_child_launch() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        let plan = make_plan(
            &conn,
            dir.path(),
            config.clone(),
            Some(SharingMode::Selected),
            &[],
            true,
        )
        .unwrap();
        save_json(&dir.path().join("sharing-change.json"), &plan).unwrap();
        delivery::cancel_job(&conn, &config.job_id).unwrap();

        assert!(prepare_restart(dir.path()).unwrap());

        assert!(!dir.path().join("sharing-change.json").exists());
        let recovered = read_config(dir.path()).unwrap();
        assert_eq!(mode(&recovered), SharingMode::Selected);
        assert_eq!(excluded(&conn).unwrap().len(), 2);
        assert_eq!(
            delivery::status(&conn, &recovered.job_id).unwrap().state,
            "active"
        );
    }
    #[test]
    fn unknown_selection_is_rejected_before_any_generation_change() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        let collector_lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.path().join("collector.lock"))
            .unwrap();
        collector_lock.lock_exclusive().unwrap();
        assert!(collector::running(dir.path()).unwrap());
        let error = change(dir.path(), None, &["claude:missing".into()], true).unwrap_err();
        assert!(error.to_string().contains("Unknown session"));
        assert!(!dir.path().join("stop.json").exists());
        assert!(!dir.path().join("sharing-change.json").exists());
        assert_eq!(
            delivery::status(&conn, &config.job_id).unwrap().state,
            "active"
        );
    }
    #[test]
    fn changing_a_stopped_install_does_not_start_a_collector() {
        let (dir, _) = fixture(SharingMode::Selected);
        assert!(!collector::running(dir.path()).unwrap());
        change(dir.path(), None, &["claude:old".into()], true).unwrap();
        assert!(!collector::running(dir.path()).unwrap());
        assert!(!dir.path().join("runtime.json").exists());
    }
    #[test]
    fn leased_batch_wins_over_pending_for_the_same_session() {
        let id = parse_key("claude:old").unwrap();
        for order in [[false, true], [true, false]] {
            let mut pending = HashMap::new();
            for leased in order {
                mark_pending(&mut pending, id.clone(), leased);
            }
            assert_eq!(pending.get(&id), Some(&true));
        }
    }
    #[test]
    fn queued_status_identifies_actual_pending_batch_sessions() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = delivery::open_db(&dir.path().join("history.db")).unwrap();
        for _ in 0..50 {
            if delivery::prepare_batch(&conn, &config.job_id, collector::now())
                .unwrap()
                .batch_id
                .is_some()
            {
                break;
            }
        }
        let rows = session_rows(dir.path(), &config, 500).unwrap();
        assert!(rows.iter().any(|r| r["status"] == "queued"));
        let claim = delivery::claim_batch(
            &conn,
            &config.job_id,
            "desktop-test",
            60_000,
            &collector::now,
        )
        .unwrap();
        assert!(claim.is_some());
        assert!(session_rows(dir.path(), &config, 500)
            .unwrap()
            .iter()
            .any(|r| r["status"] == "uploading"));
        let keys = [
            parse_key("claude:old").unwrap(),
            parse_key("codex:recent").unwrap(),
        ];
        let keyed = session_rows_selected_within(
            dir.path(),
            &config,
            200,
            delivery::SESSION_STATUS_BUDGET,
            Some(&keys),
        )
        .unwrap();
        assert_eq!(
            keyed,
            session_rows(dir.path(), &config, 500).unwrap(),
            "candidate enrichment preserves leased-batch semantics"
        );
        assert_eq!(
            session_rows(dir.path(), &config, 1).unwrap()[0]["session_id"],
            "recent"
        );
    }

    #[test]
    fn keyed_enrichment_reads_only_candidates_and_never_deserializes_pending_payloads() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = delivery::open_db(&dir.path().join("history.db")).unwrap();
        crate::history::delivery::test_evidence(&conn).execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10000)
            INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) SELECT 'codex','archive-'||x,'Unrelated historical metadata',100+x FROM n;").unwrap();
        for _ in 0..50 {
            if delivery::prepare_batch(&conn, &config.job_id, collector::now())
                .unwrap()
                .batch_id
                .is_some()
            {
                break;
            }
        }
        let keys = [parse_key("claude:old").unwrap()];
        let rows = session_rows_selected_within(
            dir.path(),
            &config,
            1,
            delivery::SESSION_STATUS_BUDGET,
            Some(&keys),
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0]["session_id"], "old",
            "candidate predates ten thousand unrelated rows"
        );
        assert_eq!(rows[0]["status"], "queued");
        conn.execute_batch(
            "DROP TRIGGER delivery_pending_sessions_update;
            UPDATE delivery_batches SET payload='malformed retained payload';",
        )
        .unwrap();
        assert!(
            pending_batches(&conn, &config.job_id).is_err(),
            "old all-batch deserialization cannot answer this fixture"
        );
        for _ in 0..3 {
            let rows = session_rows_selected_within(
                dir.path(),
                &config,
                1,
                delivery::SESSION_STATUS_BUDGET,
                Some(&keys),
            )
            .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["session_id"], "old");
            assert_eq!(rows[0]["status"], "queued");
        }
        crate::history::delivery::test_evidence(&conn).execute("UPDATE sessions SET title='Candidate changed' WHERE source='claude' AND session_id='old'", []).unwrap();
        let rows = session_rows_selected_within(
            dir.path(),
            &config,
            1,
            delivery::SESSION_STATUS_BUDGET,
            Some(&keys),
        )
        .unwrap();
        assert_eq!(rows[0]["title"], "Candidate changed");
    }

    #[test]
    fn keyed_enrichment_preserves_all_new_and_selected_policy() {
        let keys = [
            parse_key("claude:old").unwrap(),
            parse_key("codex:recent").unwrap(),
        ];
        for sharing in [SharingMode::All, SharingMode::New, SharingMode::Selected] {
            let (directory, config) = fixture(sharing);
            delivery::open_db(&directory.path().join("history.db")).unwrap();
            let keyed = session_rows_selected_within(
                directory.path(),
                &config,
                200,
                delivery::SESSION_STATUS_BUDGET,
                Some(&keys),
            )
            .unwrap();
            assert_eq!(keyed, session_rows(directory.path(), &config, 500).unwrap());
        }
    }
    #[test]
    fn catalog_first_paint_does_not_read_transcripts() {
        let (dir, config) = fixture(SharingMode::All);
        let transcript = dir.path().join("changed.jsonl");
        fs::write(
            &transcript,
            "{\"type\":\"turn_context\",\"payload\":{\"model\":\"new-model\"}}\n",
        )
        .unwrap();
        delivery::test_evidence(&db(dir.path()).unwrap())
            .execute(
                "UPDATE sessions SET raw_path=?1 WHERE session_id='recent'",
                [transcript.to_string_lossy().as_ref()],
            )
            .unwrap();
        let rows = catalog_session_rows(dir.path(), &config, 2).unwrap();
        let row = rows
            .iter()
            .find(|row| row["session_id"] == "recent")
            .unwrap();
        assert_eq!(row["last_activity_ms"], 20);
        assert_ne!(row["models"], json!(["new-model"]));
        assert_eq!(row["status"], "checking");
        assert_eq!(rows.len(), 2);
        // Enrichment sees the file changes; the first paint stays with the
        // durable catalog even when those files are slow or inaccessible.
        let enriched = session_rows(dir.path(), &config, 2).unwrap();
        let row = enriched
            .iter()
            .find(|row| row["session_id"] == "recent")
            .unwrap();
        assert_eq!(row["models"], json!(["new-model"]));
    }

    #[test]
    fn transcript_mtime_reorders_the_page_and_is_the_displayed_activity() {
        let (dir, config) = fixture(SharingMode::All);
        let transcript = dir.path().join("old-transcript.jsonl");
        fs::write(&transcript, b"").unwrap();
        let modified = UNIX_EPOCH + Duration::from_secs(3);
        fs::File::open(&transcript)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(modified))
            .unwrap();
        delivery::test_evidence(&db(dir.path()).unwrap())
            .execute(
                "UPDATE sessions SET raw_path=?1 WHERE source='claude' AND session_id='old'",
                [transcript.to_string_lossy().as_ref()],
            )
            .unwrap();

        // `old` is outside the catalog's requested first row (10 < 20), but
        // its transcript is newer. It must enter that page and carry the same
        // effective timestamp used to put it there.
        let rows = session_rows(dir.path(), &config, 1).unwrap();
        assert_eq!(rows[0]["session_id"], "old");
        assert_eq!(rows[0]["last_activity_ms"], 3_000);
    }
    #[test]
    fn session_rows_include_current_model_and_reasoning_without_uploading() {
        let (dir, config) = fixture(SharingMode::Selected);
        let transcript = dir.path().join("codex.jsonl");
        fs::write(
            &transcript,
            "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6\",\"effort\":\"high\"}}\n",
        )
        .unwrap();
        delivery::test_evidence(&db(dir.path()).unwrap())
            .execute(
                "UPDATE sessions SET raw_path=?1 WHERE source='codex' AND session_id='recent'",
                [transcript.to_string_lossy().as_ref()],
            )
            .unwrap();
        let rows = session_rows(dir.path(), &config, 10).unwrap();
        let row = rows.iter().find(|r| r["session_id"] == "recent").unwrap();
        assert_eq!(row["models"], json!(["gpt-6"]));
        assert_eq!(row["reasoning_effort"], "high");
        assert_eq!(row["included"], false);
        assert!(
            row.get("_query_execution").is_none(),
            "legacy rows do not expose the query-private cache"
        );
        let keys = [SessionIdentity {
            source: "codex".into(),
            session_id: "recent".into(),
        }];
        let keyed = session_rows_selected_within(
            dir.path(),
            &config,
            1,
            Duration::from_secs(1),
            Some(&keys),
        )
        .unwrap();
        let observed: session_rows::query_observation::ObservedSession<Value> =
            serde_json::from_value(keyed[0].clone()).unwrap();
        let observed = observed.observation.unwrap();
        assert_eq!(observed.model, "gpt-6");
        assert_eq!(observed.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(
            observed.source_fingerprint,
            session_rows::query_observation::source_fingerprint(&transcript)
        );
        fs::write(&transcript, "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6-mini\",\"effort\":\"low\"}}\n").unwrap();
        let rows = session_rows(dir.path(), &config, 10).unwrap();
        let row = rows.iter().find(|r| r["session_id"] == "recent").unwrap();
        assert_eq!(row["models"], json!(["gpt-6-mini"]));
        assert_eq!(row["reasoning_effort"], "low");
        fs::write(
            &transcript,
            "{\"type\":\"turn_context\",\"payload\":{\"effort\":\"high\"}}\n",
        )
        .unwrap();
        let fallback = session_rows_selected_within(
            dir.path(),
            &config,
            1,
            Duration::from_secs(1),
            Some(&keys),
        )
        .unwrap();
        let fallback: session_rows::query_observation::ObservedSession<Value> =
            serde_json::from_value(fallback[0].clone()).unwrap();
        assert!(
            fallback.observation.is_none(),
            "catalog fallback plus effort does not establish a current-model observation"
        );
    }
    #[test]
    fn transcript_metadata_wait_is_bounded() {
        let (dir, _) = fixture(SharingMode::All);
        let store = super::super::history::open_read(&dir.path().join("history.db")).unwrap();
        let mut session = super::super::history::catalog(&store, ai_hist::SessionScope::All, 1)
            .unwrap()
            .remove(0);
        session.raw_path = Some(dir.path().join("held-transcript.jsonl"));
        let catalog_activity = session.last_activity_ms;
        let mut ranked = vec![RankedSession {
            profile: None,
            metadata: SessionMetadata::default(),
            session,
            last_activity_ms: catalog_activity,
            is_agent: false,
        }];
        // Retaining each response sender simulates metadata workers that never
        // return. The request must keep the catalog value and hit its deadline.
        let mut held = Vec::new();
        let started = Instant::now();
        refresh_last_activity_with(&mut ranked, Duration::from_millis(20), None, true, |job| {
            held.push(job);
            Ok(())
        });
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(ranked[0].last_activity_ms, catalog_activity);
    }
    #[test]
    fn subagents_are_not_listed_and_headless_sessions_sort_last() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "UPDATE sessions SET originator='codex_exec' WHERE source='codex' AND session_id='recent'",
            [],
        )
        .unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('claude','child','Delegated work',30)",
            [],
        )
        .unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) \
             VALUES('claude','old','child-edge','child','delegated','observed','test',1,1)",
            [],
        )
        .unwrap();

        let rows = session_rows(dir.path(), &config, 4).unwrap();
        let listed: Vec<_> = rows.iter().map(|row| row["session_id"].clone()).collect();
        assert_eq!(
            listed,
            ["old", "recent"],
            "a subagent is part of its session"
        );
        assert_eq!(rows[0]["is_agent"], false);
        assert_eq!(rows[1]["is_agent"], true);
    }

    #[test]
    fn a_conductor_session_is_a_persons_session() {
        let workspace = Some("/Users/me/conductor/workspaces/app/caracas");
        assert!(!headless_session(Some("codex_sdk_ts"), workspace));
        assert!(headless_session(
            Some("codex_sdk_ts"),
            Some("/Users/me/src/app")
        ));
        assert!(headless_session(Some("codex_sdk_ts"), None));
        assert!(!headless_session(Some("codex_cli_rs"), workspace));
    }

    /// A subagent is shared as part of the session that delegated to it: it
    /// joins the job in the same change that selects its session (its old
    /// exclusion lifted), its records are admitted, it is never selected apart
    /// from it, and it leaves in the same change that deselects its session.
    #[test]
    fn a_subagent_is_shared_as_part_of_its_session() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('claude','child','Delegated work',30)",
            [],
        )
        .unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) \
             VALUES('claude','old','child-edge','child','delegated','observed','test',1,1), \
                   ('claude','child','grandchild-edge','grandchild','delegated','observed','test',1,1)",
            [],
        )
        .unwrap();
        let identity = |session: &str| SessionIdentity {
            source: "claude".into(),
            session_id: session.into(),
        };
        // Withheld by an earlier baseline, as every identity then was.
        delivery::set_session_excluded(&conn, &identity("child"), true).unwrap();

        // Selecting a subagent on its own is refused, with its session named.
        let keys = vec![parse_key("claude:child").unwrap()];
        let refused = match make_plan(&conn, dir.path(), config.clone(), None, &keys, true) {
            Ok(_) => panic!("a subagent was selected on its own"),
            Err(error) => error.to_string(),
        };
        assert!(refused.contains("subagent"), "{refused}");
        assert!(
            delivery::set_job_session(&conn, &config.job_id, &identity("child"), true).is_err()
        );

        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let job_id = config.job_id.clone();
        let members = |conn: &Connection| {
            let mut members = delivery::job_sessions(conn, &job_id).unwrap();
            members.sort_by(|a, b| a.session_id.cmp(&b.session_id));
            members
        };
        assert_eq!(
            members(&conn),
            [identity("child"), identity("grandchild"), identity("old")],
            "the subagents joined in the change that selected their session"
        );
        assert!(!excluded(&conn).unwrap().contains(&identity("child")));
        assert_eq!(
            delivery::job_selected_sessions(&conn, &config.job_id).unwrap(),
            [identity("old")]
        );
        assert!(!delivery::sync_delegated_members(&conn, &config.job_id).unwrap());
        // The subagent's records, and the edge naming it, are uploaded with it.
        delivery::prepare_batch(&conn, &config.job_id, collector::now())
            .unwrap()
            .batch_id
            .unwrap();
        let pending = |needle: &str| -> bool {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM delivery_batches WHERE state='pending' AND instr(payload, ?1) > 0)",
                [needle],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(
            pending("\"session_id\":\"child\""),
            "the subagent's record was withheld"
        );
        assert!(
            pending("\"kind\":\"relationship\""),
            "the edge to the subagent was withheld"
        );
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        // The session is not uploaded while its subagent's work is not.
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "UPDATE sessions SET first_prompt='More delegated work' WHERE session_id='child'",
                [],
            )
            .unwrap();
        delivery::prepare_batch(&conn, &config.job_id, collector::now())
            .unwrap()
            .batch_id
            .unwrap();
        assert!(!pending("\"session_id\":\"old\""));
        assert_eq!(status_of(dir.path(), &config, "old"), "queued");
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");

        // Deselecting the session takes its subagents with it, in the same change.
        apply(dir.path(), config, None, &["claude:old"], false);
        assert!(members(&conn).is_empty());
    }

    /// A session of its own that is also part of a selected one (a remote
    /// session's local transcript) is selected in its own right once chosen:
    /// it stays selected, and hydrated on its own, when its parent leaves.
    #[test]
    fn a_session_chosen_in_its_own_right_outlives_its_parent() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('claude','local','Local transcript',30)",
            [],
        )
        .unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) \
             VALUES('claude','old','materialized','local','materialized_local','observed','test',1,1)",
            [],
        )
        .unwrap();
        let identity = |session: &str| SessionIdentity {
            source: "claude".into(),
            session_id: session.into(),
        };
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        assert_eq!(
            delivery::job_selected_sessions(&conn, &config.job_id).unwrap(),
            [identity("old")],
            "it came in as part of its parent"
        );
        let config = apply(dir.path(), config, None, &["claude:local"], true);
        let mut selected = delivery::job_selected_sessions(&conn, &config.job_id).unwrap();
        selected.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        assert_eq!(selected, [identity("local"), identity("old")]);
        let config = apply(dir.path(), config, None, &["claude:old"], false);
        assert_eq!(
            delivery::job_sessions(&conn, &config.job_id).unwrap(),
            [identity("local")]
        );
    }

    /// Stale subagent selections cannot keep one another in the job: none of
    /// them is a root, so nothing below them comes in through them.
    #[test]
    fn stale_subagent_selections_do_not_keep_each_other() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        for session in ["first", "second"] {
            crate::history::delivery::test_evidence(&conn).execute(
                "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('claude',?1,'Delegated work',30)",
                [session],
            )
            .unwrap();
        }
        let config = apply(
            dir.path(),
            config,
            None,
            &["claude:first", "claude:second"],
            true,
        );
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) \
             VALUES('claude','old','a','first','delegated','observed','test',1,1), \
                   ('claude','first','b','second','delegated','observed','test',1,1), \
                   ('claude','second','c','below','delegated','observed','test',1,1)",
            [],
        )
        .unwrap();
        delivery::sync_delegated_members(&conn, &config.job_id).unwrap();
        assert!(delivery::job_sessions(&conn, &config.job_id)
            .unwrap()
            .is_empty());
    }

    /// A session selected before it was known to be a subagent comes and
    /// goes with its session once it is known: delegated while its session
    /// is selected, removed while it is not, and dropped from the selection
    /// manifest so a later change does not trip over it.
    #[test]
    fn a_subagent_selected_before_it_was_known_follows_its_session() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('claude','child','Delegated work',30)",
            [],
        )
        .unwrap();
        let identity = |session: &str| SessionIdentity {
            source: "claude".into(),
            session_id: session.into(),
        };
        let config = apply(dir.path(), config, None, &["claude:child"], true);
        assert_eq!(
            delivery::job_selected_sessions(&conn, &config.job_id).unwrap(),
            [identity("child")]
        );
        // The delegation is recorded only now, with work it delegated in turn.
        crate::history::delivery::test_evidence(&conn).execute(
            "INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) \
             VALUES('claude','old','child-edge','child','delegated','observed','test',1,1), \
                   ('claude','child','grandchild-edge','grandchild','delegated','observed','test',1,1)",
            [],
        )
        .unwrap();
        // Its session is not selected: it is no longer shared on its own, and
        // nothing it delegated comes in through it.
        assert!(delivery::sync_delegated_members(&conn, &config.job_id).unwrap());
        assert!(delivery::job_sessions(&conn, &config.job_id)
            .unwrap()
            .is_empty());
        // A later change drops it from the manifest instead of failing on it.
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        assert_eq!(selected(dir.path()).unwrap(), [identity("old")]);
        assert_eq!(
            delivery::job_selected_sessions(&conn, &config.job_id).unwrap(),
            [identity("old")]
        );
        assert!(delivery::job_session_included(&conn, &config.job_id, &identity("child")).unwrap());
    }
    fn status_of(dir: &Path, config: &Config, session_id: &str) -> Value {
        session_rows(dir, config, 500)
            .unwrap()
            .into_iter()
            .find(|r| r["session_id"] == session_id)
            .unwrap()["status"]
            .clone()
    }
    #[test]
    fn a_delivered_session_is_uploaded_while_the_job_has_a_backlog() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude','old','later',1,'user','text','synthetic transcript line')",[]).unwrap();
        assert!(
            delivery::status(&conn, &config.job_id)
                .unwrap()
                .unqueued_changes
                > 0
        );
        // Only the session the unexamined change belongs to waits.
        assert_eq!(status_of(dir.path(), &config, "old"), "shared");
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
    }
    #[test]
    fn a_member_is_uploaded_only_once_its_backfill_is_acknowledged() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        assert_eq!(status_of(dir.path(), &config, "old"), "shared");
        assert_eq!(status_of(dir.path(), &config, "recent"), "not_shared");
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude','old','later',1,'user','text','synthetic transcript line')",[]).unwrap();
        assert_eq!(status_of(dir.path(), &config, "old"), "shared");
    }
    #[test]
    fn a_batch_prepared_after_the_positions_were_read_keeps_its_session_waiting() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude','old','later',1,'user','text','synthetic transcript line')",[]).unwrap();
        let old = parse_key("claude:old").unwrap();
        let positions = delivery::upload_positions(&conn, &config.job_id).unwrap();
        // The collector prepares the change between the listing's reads: the
        // job moves past it and the pending batch was read before it existed.
        while delivery::prepare_batch(&conn, &config.job_id, collector::now())
            .unwrap()
            .batch_id
            .is_none()
        {}
        let unsent =
            delivery::unsent_sessions(&conn, &positions, std::slice::from_ref(&old)).unwrap();
        assert!(unsent.contains(&old));
    }
    #[test]
    fn a_member_added_after_the_positions_were_read_waits() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let positions = delivery::upload_positions(&conn, &config.job_id).unwrap();
        let recent = parse_key("codex:recent").unwrap();
        assert!(!positions.member(&recent));
        apply(dir.path(), config, None, &["codex:recent"], true);
        let unsent =
            delivery::unsent_sessions(&conn, &positions, std::slice::from_ref(&recent)).unwrap();
        assert!(unsent.contains(&recent));
    }
    fn status_within(dir: &Path, config: &Config, session_id: &str, budget: Duration) -> Value {
        session_rows_within(dir, config, 500, budget)
            .unwrap()
            .into_iter()
            .find(|r| r["session_id"] == session_id)
            .unwrap()["status"]
            .clone()
    }
    fn add_event(conn: &Connection, session_id: &str, uid: &str) {
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude',?1,?2,1,'user','text','synthetic transcript line')", rusqlite::params![session_id, uid]).unwrap();
    }
    #[test]
    fn a_listing_out_of_time_says_checking_rather_than_waiting() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        // The job has not reached this change, so deciding either session
        // needs a read; with no time for it neither is claimed to wait.
        add_event(&conn, "old", "later");
        assert_eq!(
            status_within(dir.path(), &config, "old", Duration::ZERO),
            "checking"
        );
        assert_eq!(
            status_within(dir.path(), &config, "recent", Duration::ZERO),
            "checking"
        );
        // Given time, only the session with the unsent change waits.
        assert_eq!(status_of(dir.path(), &config, "old"), "shared");
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
    }
    #[test]
    fn a_proven_upload_is_not_read_again_until_its_session_changes() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        add_event(&conn, "old", "later");
        // Prove "recent" uploaded while the job is still behind on "old".
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
        // With no time to read anything, the proof alone answers for the
        // session nothing has changed in since.
        assert_eq!(
            status_within(dir.path(), &config, "recent", Duration::ZERO),
            "uploaded"
        );
        assert_eq!(
            status_within(dir.path(), &config, "old", Duration::ZERO),
            "checking"
        );
        // A new change to the proven session withdraws its proof.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('codex','recent','later',1,'user','text','synthetic transcript line')",[]).unwrap();
        assert_eq!(
            status_within(dir.path(), &config, "recent", Duration::ZERO),
            "checking"
        );
        assert_eq!(status_of(dir.path(), &config, "recent"), "shared");
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
    }
    #[test]
    fn a_proof_does_not_survive_a_change_in_what_the_job_sends() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        add_event(&conn, "old", "later");
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
        let cache_path = dir.path().join(STATUS_CACHE);
        let proven = fs::read(&cache_path).unwrap();
        let unchanged = |dir: &Path| status_within(dir, &config, "recent", Duration::ZERO);
        assert_eq!(unchanged(dir.path()), "uploaded");
        // An exclusion changes what the job may send.
        conn.execute(
            "INSERT INTO delivery_exclusions(source,session_id) VALUES('claude','elsewhere')",
            [],
        )
        .unwrap();
        assert_eq!(unchanged(dir.path()), "checking");
        conn.execute(
            "DELETE FROM delivery_exclusions WHERE session_id='elsewhere'",
            [],
        )
        .unwrap();
        // A proof from a position the job has since moved back from.
        fs::write(&cache_path, &proven).unwrap();
        assert_eq!(unchanged(dir.path()), "uploaded");
        let mut moved: Value = serde_json::from_slice(&proven).unwrap();
        moved["cursor"] = json!(i64::MAX);
        fs::write(&cache_path, serde_json::to_vec(&moved).unwrap()).unwrap();
        assert_eq!(unchanged(dir.path()), "checking");
        // A proof numbered in another feed epoch.
        let mut other: Value = serde_json::from_slice(&proven).unwrap();
        other["feed_epoch"] = json!(other["feed_epoch"].as_u64().unwrap().wrapping_add(1));
        fs::write(&cache_path, serde_json::to_vec(&other).unwrap()).unwrap();
        assert_eq!(unchanged(dir.path()), "checking");
        // A proof for another job: a restarted job sends everything again.
        fs::write(&cache_path, &proven).unwrap();
        delivery::cancel_job(&conn, &config.job_id).unwrap();
        let job = DeliveryJobConfig {
            destination_id: "relayhistory".into(),
            instance_id: "teams-probe".into(),
            account_id: crate::history::destination::account_id("org", Some("workspace")),
            mapping_version: crate::history::destination::MAPPING_VERSION.into(),
            selection: collector::selection(true),
            limits: Default::default(),
        };
        let job = delivery::create_job(&conn, &job, collector::now()).unwrap();
        let restarted = Config {
            job_id: job.job_id,
            ..config.clone()
        };
        assert_eq!(
            status_within(dir.path(), &restarted, "recent", Duration::ZERO),
            "checking"
        );
    }
    #[test]
    fn a_cache_that_cannot_be_read_only_costs_a_read() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        fs::write(dir.path().join(STATUS_CACHE), b"not json").unwrap();
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
    }
    /// Acknowledge the job's one unresolved batch.
    fn acknowledge_pending(conn: &Connection, job_id: &str) {
        let now = collector::now();
        let claim = delivery::claim_batch(conn, job_id, "test", 30_000, &|| now)
            .unwrap()
            .unwrap();
        delivery::store_prepared_payload(
            conn,
            &claim.lease,
            &claim.batch.mapping_version,
            "application/json",
            "{}",
            &|| now,
        )
        .unwrap();
        let ack = delivery::DeliveryAcknowledgment {
            batch_id: claim.batch.batch_id.clone(),
            accepted_revision_ids: claim
                .batch
                .records
                .iter()
                .map(|record| record.revision_id.clone())
                .collect(),
            unsupported_revision_ids: vec![],
            suppressed_revision_ids: vec![],
            rejected_revision_ids: vec![],
            isolation_frontier: vec![],
            acceptance_level: delivery::AcceptanceLevel::Durable,
        };
        delivery::acknowledge(conn, &claim.lease, &ack, &|| now).unwrap();
    }
    #[test]
    fn a_pending_edge_keeps_its_child_member_queued() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','child','Spawned',30)", []).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','edge','child','delegation','observed','fixture',1,1)",[]).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let config = apply(dir.path(), config, None, &["claude:child"], true);
        let limit = |records: i64| {
            conn.execute(
                "UPDATE delivery_jobs SET config_json=json_set(config_json,'$.limits.max_batch_records',?) WHERE id=?",
                rusqlite::params![records, config.job_id],
            )
            .unwrap();
        };
        let edge_pending = || -> bool {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM delivery_batches WHERE state='pending' AND payload LIKE '%\"kind\":\"relationship\"%')",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        // The child's own catalog record fills a one-record batch, which is
        // acknowledged. The next preparation finishes its own changes, then
        // queues the edge that names it (stored under the parent) alone and
        // finishes its backfill.
        limit(1);
        delivery::prepare_batch(&conn, &config.job_id, collector::now())
            .unwrap()
            .batch_id
            .unwrap();
        assert!(!edge_pending());
        acknowledge_pending(&conn, &config.job_id);
        limit(100);
        delivery::prepare_batch(&conn, &config.job_id, collector::now())
            .unwrap()
            .batch_id
            .unwrap();
        assert!(edge_pending());
        let backfilled: bool = conn
            .query_row(
                "SELECT bootstrap_done FROM delivery_session_members WHERE session_id='child'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(backfilled);
        // The child's own records are all acknowledged; only the edge waits.
        assert_eq!(status_of(dir.path(), &config, "child"), "queued");
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "child"), "uploaded");
    }
    #[test]
    fn a_new_edge_keeps_its_child_waiting_before_it_is_prepared() {
        let (dir, config) = fixture(SharingMode::All);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
        // A new edge is stored under its parent, but names the child.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('codex','other','edge','recent','delegation','observed','fixture',1,1)",[]).unwrap();
        assert_eq!(status_of(dir.path(), &config, "recent"), "shared");
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "recent"), "uploaded");
    }
    #[test]
    fn an_edge_from_a_nonmember_parent_does_not_hold_back_its_child() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        // The parent is no member, so the job never sends this edge.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','outsider','edge','old','delegation','observed','fixture',1,1)",[]).unwrap();
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
    }
    #[test]
    fn a_parent_does_not_wait_on_a_backfilling_child_it_was_added_after() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','child','Spawned',30)", []).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','edge','child','delegation','observed','fixture',1,1)",[]).unwrap();
        // The child joins first, then the parent: the parent's backfill owns
        // the edge, and nothing the child still backfills can send it.
        let config = apply(dir.path(), config, None, &["claude:child"], true);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        conn.execute(
            "UPDATE delivery_session_members SET bootstrap_done=1 WHERE session_id='old'",
            [],
        )
        .unwrap();
        assert_eq!(status_of(dir.path(), &config, "child"), "shared");
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
    }
    #[test]
    fn a_parent_does_not_wait_for_an_edge_a_finished_child_backfill_sent() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        // The edge is written past the parent's cutoff, and the child joins
        // after it: the child's backfill owns and sends the edge.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','child','Spawned',30)", []).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','edge','child','delegation','observed','fixture',1,1)",[]).unwrap();
        let config = apply(dir.path(), config, None, &["claude:child"], true);
        // Hold the job's own position behind the edge while the child's
        // backfill sends and acknowledges it.
        let behind: i64 = conn
            .query_row(
                "SELECT journal_cursor FROM delivery_jobs WHERE id=?",
                [&config.job_id],
                |r| r.get(0),
            )
            .unwrap();
        acknowledge_everything(&conn, &config.job_id);
        conn.execute(
            "UPDATE delivery_jobs SET journal_cursor=? WHERE id=?",
            rusqlite::params![behind.min(1), config.job_id],
        )
        .unwrap();
        assert_eq!(status_of(dir.path(), &config, "child"), "uploaded");
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
    }
    #[test]
    fn a_child_does_not_wait_for_an_edge_a_finished_parent_backfill_sent() {
        let (dir, config) = fixture(SharingMode::Selected);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','child','Spawned',30)", []).unwrap();
        let config = apply(dir.path(), config, None, &["claude:child"], true);
        acknowledge_everything(&conn, &config.job_id);
        // The edge is written past the child's cutoff and the parent joins
        // after it: the parent's backfill owns and sends the edge.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','edge','child','delegation','observed','fixture',1,1)",[]).unwrap();
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        acknowledge_everything(&conn, &config.job_id);
        // Hold the job's own position behind the edge.
        conn.execute(
            "UPDATE delivery_jobs SET journal_cursor=1 WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        assert_eq!(status_of(dir.path(), &config, "child"), "uploaded");
    }
    #[test]
    fn a_drain_pages_past_withheld_edges_to_what_it_sends() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        // More withheld edges (to non-member children) than one drain page:
        // the drain reads every page, reaches the end, and nothing waits.
        for index in 0..40 {
            crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old',?1,?2,'delegation','observed','fixture',1,1)",rusqlite::params![format!("edge-{index}"), format!("outsider-{index}")]).unwrap();
        }
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        // A change the job sends, after all of them: the drain pages on to it.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude','old','later',1,'user','text','synthetic transcript line')",[]).unwrap();
        assert_eq!(status_of(dir.path(), &config, "old"), "shared");
    }
    #[test]
    fn an_edge_to_or_from_an_excluded_session_does_not_hold_back_a_new_one() {
        // New-only sharing excludes the sessions that existed at setup.
        let (dir, config) = fixture(SharingMode::New);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','fresh','New work',40)", []).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "not_shared");
        assert_eq!(status_of(dir.path(), &config, "fresh"), "uploaded");
        // Stored under the new session, naming an excluded child.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','fresh','down','old','delegation','observed','fixture',1,1)",[]).unwrap();
        assert_eq!(status_of(dir.path(), &config, "fresh"), "uploaded");
        // Stored under an excluded parent, naming the new session.
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','up','fresh','delegation','observed','fixture',1,1)",[]).unwrap();
        assert_eq!(status_of(dir.path(), &config, "fresh"), "uploaded");
    }
    #[test]
    fn a_parent_waits_while_a_backfilling_child_member_may_send_its_edge() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','child','Spawned',30)", []).unwrap();
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','old','edge','child','delegation','observed','fixture',1,1)",[]).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        // The child joins later: its backfill sends the edge stored under the
        // parent, so the parent is not uploaded until that backfill finishes.
        let config = apply(dir.path(), config, None, &["claude:child"], true);
        assert_eq!(status_of(dir.path(), &config, "old"), "shared");
        acknowledge_everything(&conn, &config.job_id);
        assert_eq!(status_of(dir.path(), &config, "old"), "uploaded");
        assert_eq!(status_of(dir.path(), &config, "child"), "uploaded");
    }
    #[test]
    fn legacy_config_retains_its_sharing_choice() {
        let (_, config) = fixture(SharingMode::New);
        let mut value = serde_json::to_value(config).unwrap();
        value.as_object_mut().unwrap().remove("sharing_mode");
        assert_eq!(
            mode(&serde_json::from_value(value).unwrap()),
            SharingMode::New
        );
    }

    /// A store an older build wrote: one read index missing, which a
    /// read-only open refuses and a writable open adds back.
    fn make_stale(dir: &Path) {
        Connection::open(dir.join("history.db"))
            .unwrap()
            .execute_batch("DROP INDEX idx_tool_calls_page_v2;")
            .unwrap();
    }
    fn migrated(dir: &Path) -> bool {
        Connection::open(dir.join("history.db"))
            .unwrap()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='idx_tool_calls_page_v2')",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// The desktop polls status and the session list under a timeout that a
    /// migration of a large store outlasts. Killed, it rolls back and holds
    /// off the collector, so neither migrates: status says local history is
    /// upgrading and the list asks to wait for it.
    #[test]
    fn polled_reads_leave_the_upgrade_to_the_collector() {
        let (dir, config) = fixture(SharingMode::All);
        make_stale(dir.path());

        let status = status_value(dir.path()).unwrap();
        assert_eq!(status["last_cycle"]["ok"], false);
        assert_eq!(status["last_cycle"]["error_class"], "upgrading");
        assert_eq!(status["last_cycle"]["message"], UPGRADING);
        assert_eq!(status["sessions"]["total"], 0);
        assert!(!migrated(dir.path()));

        let error = session_rows(dir.path(), &config, 10).unwrap_err();
        assert!(delivery::is_upgrade_pending(&error), "{error:#}");
        assert!(!migrated(dir.path()));

        // Only the collector lock's holder migrates.
        drop(db(dir.path()).unwrap());
        assert!(migrated(dir.path()));
        let status = status_value(dir.path()).unwrap();
        assert_ne!(status["last_cycle"]["error_class"], "upgrading");
        assert_eq!(status["sessions"]["total"], 2);
        assert_eq!(session_rows(dir.path(), &config, 10).unwrap().len(), 2);
    }

    /// A failed upgrade leaves the store waiting for it, and the live run's
    /// report names the cause: status shows that, not an upgrade in progress
    /// that will never finish on its own.
    #[test]
    fn a_failed_upgrade_reports_its_cause() {
        let (dir, _config) = fixture(SharingMode::All);
        make_stale(dir.path());
        save_json(
            &dir.path().join("runtime.json"),
            &json!({"startup_id":"run","pid":1,"ready":true}),
        )
        .unwrap();
        save_json(
            &dir.path().join("cycle.json"),
            &json!({"startup_id":"run","ok":false,"error_class":"disk_full","message":"full"}),
        )
        .unwrap();
        assert_eq!(
            status_value(dir.path()).unwrap()["last_cycle"]["error_class"],
            "disk_full"
        );
        // Another run's failure is not this upgrade's.
        save_json(
            &dir.path().join("runtime.json"),
            &json!({"startup_id":"next","pid":1,"ready":true}),
        )
        .unwrap();
        assert_eq!(
            status_value(dir.path()).unwrap()["last_cycle"]["error_class"],
            "upgrading"
        );
    }

    /// A store no one can open fails every read, status's included, while the
    /// collector keeps running and reports why: status answers with that report.
    #[test]
    fn status_answers_with_the_collectors_report_when_the_store_cannot_open() {
        let (dir, _config) = fixture(SharingMode::All);
        let store = dir.path().join("history.db");
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", store.display()));
        }
        fs::create_dir(&store).unwrap();
        assert!(status_value(dir.path()).is_err());

        save_json(
            &dir.path().join("runtime.json"),
            &json!({"startup_id":"run","pid":1,"ready":true}),
        )
        .unwrap();
        save_json(
            &dir.path().join("cycle.json"),
            &json!({"startup_id":"run","ok":false,"error_class":"database_unavailable","message":"x"}),
        )
        .unwrap();
        let status = status_value(dir.path()).unwrap();
        assert_eq!(status["last_cycle"]["error_class"], "database_unavailable");
        assert_eq!(status["account_email"], "person@example.com");
        assert!(status.get("delivery").is_none());

        // A store that opens but fails a later read falls back the same way.
        fs::remove_dir(&store).unwrap();
        let queue = delivery::upload_queue_path(&store);
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", queue.display()));
        }
        drop(db(dir.path()).unwrap());
        Connection::open(&store)
            .unwrap()
            .execute_batch("DROP TABLE change_feed_store;")
            .unwrap();
        let status = status_value(dir.path()).unwrap();
        assert_eq!(status["last_cycle"]["error_class"], "database_unavailable");
        fs::remove_file(dir.path().join("cycle.json")).unwrap();
        assert!(status_value(dir.path()).is_err(), "a later read must fail");
    }

    /// Pause, resume and compaction run beside the collector and under the
    /// desktop's timeouts, so they refuse a store waiting for its upgrade
    /// rather than start it, in words the desktop can show.
    #[test]
    fn control_actions_refuse_a_store_waiting_for_its_upgrade() {
        let (dir, _config) = fixture(SharingMode::All);
        make_stale(dir.path());
        let error = control_db(dir.path()).unwrap_err();
        assert_eq!(error.to_string(), UPGRADING);
        assert!(!migrated(dir.path()));

        // A store from before the change feed is refused the same way.
        drop(db(dir.path()).unwrap());
        Connection::open(dir.path().join("history.db"))
            .unwrap()
            .execute_batch(
                "DELETE FROM schema_migrations WHERE name = 'change_feed_v2'; \
                 DELETE FROM change_feed_store;",
            )
            .unwrap();
        // The open itself accepts it; only the feed says it predates its schema.
        super::super::history::open_read(&dir.path().join("history.db")).unwrap();
        let error = delivery::open_control_db(&dir.path().join("history.db")).unwrap_err();
        assert!(delivery::is_upgrade_pending(&error), "{error:#}");
    }

    /// A store that predates only the change feed opens and lists sessions as
    /// before, so status and the session list ask the feed too: otherwise they
    /// show the last verdict, or sessions as uploaded, through the upgrade.
    #[test]
    fn polled_reads_see_a_store_waiting_only_for_the_feed() {
        let (dir, config) = fixture(SharingMode::All);
        Connection::open(dir.path().join("history.db"))
            .unwrap()
            .execute_batch(
                "DELETE FROM schema_migrations WHERE name = 'change_feed_v2'; \
                 DELETE FROM change_feed_store;",
            )
            .unwrap();
        let status = status_value(dir.path()).unwrap();
        assert_eq!(status["last_cycle"]["error_class"], "upgrading");
        let error = session_rows(dir.path(), &config, 10).unwrap_err();
        assert!(delivery::is_upgrade_pending(&error), "{error:#}");

        drop(db(dir.path()).unwrap());
        assert_ne!(
            status_value(dir.path()).unwrap()["last_cycle"]["error_class"],
            "upgrading"
        );
        assert_eq!(session_rows(dir.path(), &config, 10).unwrap().len(), 2);
    }

    /// A collector keeps the build that launched it: a record from an older
    /// build, or from before builds were recorded, is outdated. A newer
    /// build's collector is not, so it is never replaced by a downgrade.
    /// Neither depends on whether this build owns the default core.
    #[test]
    fn a_collector_from_an_older_build_is_outdated() {
        for default_core in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let runtime = dir.path().join("runtime.json");
            assert!(!collector::outdated(dir.path(), default_core));
            save_json(&runtime, &json!({"startup_id":"1-1","pid":1,"ready":true})).unwrap();
            assert!(collector::outdated(dir.path(), default_core));
            save_json(
                &runtime,
                &json!({"startup_id":"1-1","pid":1,"ready":true,"version":"0.0.1"}),
            )
            .unwrap();
            assert!(collector::outdated(dir.path(), default_core));
            save_json(
                &runtime,
                &json!({"startup_id":"1-1","pid":1,"ready":true,"version":agent_relay_node::VERSION,
                    "revision":agent_relay_node::BUILD_REVISION}),
            )
            .unwrap();
            assert!(!collector::outdated(dir.path(), default_core));
            assert!(!collector::newer_build(dir.path()));
            save_json(
                &runtime,
                &json!({"startup_id":"1-1","pid":1,"ready":true,"version":"999999.0.0"}),
            )
            .unwrap();
            assert!(!collector::outdated(dir.path(), default_core));
            assert!(collector::newer_build(dir.path()));
        }
    }

    /// Another build of this build's release is outdated for the build that
    /// owns the default core: a release version carries no build revision,
    /// so the revision the collector recorded tells a new candidate of the
    /// installed version from the old one. A site profile built to coexist
    /// that shares the collector directory leaves it running, so two builds
    /// of one release never take turns replacing each other's collector. A
    /// record from before revisions were recorded is outdated for every
    /// build. A newer release is never replaced, whatever its revision.
    #[test]
    fn a_collector_from_another_build_of_this_release_is_outdated() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("runtime.json");
        let record = |version: &str, revision: Option<&str>| {
            let mut value = json!({"startup_id":"1-1","pid":1,"ready":true,"version":version});
            if let Some(revision) = revision {
                value["revision"] = json!(revision);
            }
            save_json(&runtime, &value).unwrap();
        };
        let this = agent_relay_node::VERSION;
        let other = format!("{}-other", agent_relay_node::BUILD_REVISION);
        for default_core in [true, false] {
            record(this, Some(agent_relay_node::BUILD_REVISION));
            assert!(!collector::outdated(dir.path(), default_core));
            record(this, Some(&other));
            assert_eq!(collector::outdated(dir.path(), default_core), default_core);
            assert!(!collector::newer_build(dir.path()));
            record(this, None);
            assert!(collector::outdated(dir.path(), default_core));
            record("999999.0.0", Some(&other));
            assert!(!collector::outdated(dir.path(), default_core));
            record("999999.0.0", None);
            assert!(!collector::outdated(dir.path(), default_core));
            record("0.0.1", Some(agent_relay_node::BUILD_REVISION));
            assert!(collector::outdated(dir.path(), default_core));
        }
    }

    #[test]
    fn replacement_handoff_holds_ownership_until_it_can_start_the_new_build() {
        let dir = tempfile::tempdir().unwrap();
        let collector_lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.path().join("collector.lock"))
            .unwrap();
        collector_lock.lock_exclusive().unwrap();
        save_json(
            &dir.path().join("runtime.json"),
            &json!({"startup_id":"old-run","version":"older-build"}),
        )
        .unwrap();
        save_json(
            &dir.path().join("stop.json"),
            &json!({"startup_id":"old-run"}),
        )
        .unwrap();
        let path = dir.path().to_owned();
        let (started, receive) = std::sync::mpsc::channel();
        let helper = std::thread::spawn(move || {
            complete_replacement_with(&path, "old-run", &|_| {
                started.send(()).unwrap();
                Ok(())
            })
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !collector::replacement_in_progress(dir.path()) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(receive.try_recv().is_err());
        FileExt::unlock(&collector_lock).unwrap();
        receive.recv_timeout(Duration::from_secs(5)).unwrap();
        helper.join().unwrap().unwrap();
    }

    #[test]
    fn reconnect_prepares_no_acknowledged_history_and_only_sends_new_changes() {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let before = delivery::status(&conn, &config.job_id).unwrap();
        retain_signed_out_install(dir.path()).unwrap();
        let restored = super::super::saved_config(dir.path()).unwrap().unwrap();
        assert_eq!(restored.job_id, config.job_id);
        save_json(&dir.path().join("config.json"), &restored).unwrap();
        enforce_selection(dir.path(), &restored).unwrap();
        let prepared = delivery::prepare_batch(&conn, &restored.job_id, collector::now()).unwrap();
        assert_eq!(
            prepared.batch_id, None,
            "reconnect must not prepare already acknowledged history"
        );
        assert!(prepared.bootstrap_complete);
        assert_eq!(status_of(dir.path(), &restored, "old"), "uploaded");
        assert_eq!(status_of(dir.path(), &restored, "recent"), "not_shared");
        assert_eq!(
            delivery::status(&conn, &restored.job_id)
                .unwrap()
                .acknowledged_records,
            before.acknowledged_records
        );
        crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES('claude','old','after-reconnect',30,'user','text','New work after signing back in')",[]).unwrap();
        let prepared = delivery::prepare_batch(&conn, &restored.job_id, collector::now()).unwrap();
        assert!(prepared.batch_id.is_some(), "new changes still upload");
        acknowledge_everything(&conn, &restored.job_id);
    }

    #[test]
    fn sign_out_preserves_workspace_delivery_and_reconnect_resumes_the_same_job() {
        let root = tempfile::tempdir().unwrap();
        let (kept, _) = fixture(SharingMode::All);
        let (gone, config) = fixture(SharingMode::Selected);
        fs::rename(kept.path(), root.path().join("kept")).unwrap();
        fs::rename(gone.path(), root.path().join("gone")).unwrap();
        let directory = root.path().join("gone");
        let identity = parse_key("claude:old").unwrap();
        save_json(&directory.join("selected.json"), &vec![identity.clone()]).unwrap();
        enforce_selection(&directory, &config).unwrap();
        let conn = db(&directory).unwrap();
        delivery::set_job_session(&conn, &config.job_id, &identity, true).unwrap();
        conn.execute(
            "UPDATE delivery_session_members SET cursor=42,bootstrap_done=1 WHERE job_id=?",
            [&config.job_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE delivery_jobs SET acknowledged_cursor=42,acknowledged_records=10 WHERE id=?",
            [&config.job_id],
        )
        .unwrap();
        conn.execute("INSERT INTO delivery_batches(id,job_id,state,records,bytes,journal_end,created_ms) VALUES ('sent',?1,'acknowledged',1,10,42,0),('queued',?1,'pending',1,10,43,0)", [&config.job_id]).unwrap();
        fs::create_dir_all(directory.join("stages")).unwrap();
        fs::write(directory.join("stages/credential.auth.json"), "secret").unwrap();
        fs::write(directory.join("devin-credential.json"), "secret").unwrap();
        assert_eq!(
            installs_value(root.path()).unwrap()["installs"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        retain_signed_out_install(&directory).unwrap();
        retain_signed_out_install(&directory).unwrap(); // crash/retry safe
        assert!(read_config(&directory).is_err());
        assert!(!directory.join("stages").exists());
        assert!(!directory.join("devin-credential.json").exists());
        assert_eq!(
            installs_value(root.path()).unwrap()["installs"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(selected(&directory).unwrap(), vec![identity]);
        let restored = super::super::saved_config(&directory).unwrap().unwrap();
        assert_eq!(restored.job_id, config.job_id);
        assert_eq!(restored.workspace_id, config.workspace_id);
        assert_eq!(mode(&restored), SharingMode::Selected);
        save_json(&directory.join("config.json"), &restored).unwrap();
        enforce_selection(&directory, &restored).unwrap();
        let progress: (i64, bool) = conn
            .query_row(
                "SELECT cursor,bootstrap_done FROM delivery_session_members WHERE job_id=?",
                [&restored.job_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(progress, (42, true));
        let counts: (i64, i64) = conn
            .query_row(
                "SELECT acknowledged_cursor,acknowledged_records FROM delivery_jobs WHERE id=?",
                [&restored.job_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (42, 10));
        let batches: Vec<(String, String)> = conn
            .prepare("SELECT id,state FROM delivery_batches ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            batches,
            vec![
                ("queued".into(), "pending".into()),
                ("sent".into(), "acknowledged".into())
            ]
        );
        assert_eq!(delivery::list_jobs(&conn).unwrap().len(), 1);
    }
}
