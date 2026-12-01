use super::*;
use rusqlite::{config::DbConfig, Connection, OpenFlags};

pub(super) struct Lifetime {
    _control: File,
    _reset: crate::history::history_access::Access,
    _migration: File,
}
impl Lifetime {
    pub fn acquire(args: &Options, input: &Input) -> Result<Self> {
        input.recheck(args)?;
        let control = admission::existing_file(&args.source_dir.join("desktop.lock"), true)?;
        fs2::FileExt::try_lock_exclusive(&control).map_err(|_| Refusal::LockBusy)?;
        let reset = crate::history::history_access::try_reader_existing(&args.reset_root)
            .map_err(|_| Refusal::LockBusy)?;
        let migration = crate::history::delivery::sidecar::snapshot_migration_lock(
            &args.source_dir.join(HISTORY),
        )
        .map_err(|_| Refusal::LockBusy)?;
        input.recheck(args)?;
        Ok(Self {
            _control: control,
            _reset: reset,
            _migration: migration,
        })
    }
    pub fn check(&self, args: &Options) -> Result<()> {
        if crate::history::history_access::reset_requested_existing(&args.reset_root)
            .map_err(|_| Refusal::MetadataFailed)?
        {
            return Err(Refusal::Cancelled);
        }
        Ok(())
    }
}

fn source(path: &Path, readonly: bool) -> Result<Connection> {
    let flags = if readonly {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)
        .map_err(|_| Refusal::SourceOpenFailed)?;
    conn.busy_timeout(Duration::from_millis(50))
        .map_err(|_| Refusal::SourceOpenFailed)?;
    let enabled = conn
        .set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .map_err(|_| Refusal::SourceOpenFailed)?;
    if !enabled {
        return Err(Refusal::SourceOpenFailed);
    }
    let mode: String = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(|_| Refusal::SourceOpenFailed)?;
    if mode != "wal" {
        return Err(Refusal::SourceOpenFailed);
    }
    Ok(conn)
}

pub(super) struct Pinned {
    pub history: Connection,
    pub queue: Connection,
    pub witness: crate::history::delivery::sidecar::SnapshotWitness,
    pub bytes: u64,
}
impl Pinned {
    pub fn open(
        args: &Options,
        input: &Input,
        hook: &mut dyn FnMut(Stage) -> Result<()>,
    ) -> Result<Self> {
        let history_path = args.source_dir.join(HISTORY);
        let queue_path = args.source_dir.join(QUEUE);
        // Existing primary files only. Ordinary admitted WAL/SHM bookkeeping
        // remains possible; no source checkpoint, schema or journalmode writes.
        hook(Stage::BeforeSourceOpen)?;
        let history_write = source(&history_path, false)?;
        let queue_write = source(&queue_path, false)?;
        let history = source(&history_path, true)?;
        let queue = source(&queue_path, true)?;
        input.recheck(args)?;
        history_write
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| Refusal::LockBusy)?;
        // Failed second fence drops/rolls back the first, never waits in reverse.
        if queue_write.execute_batch("BEGIN IMMEDIATE").is_err() {
            let _ = history_write.execute_batch("ROLLBACK");
            return Err(Refusal::LockBusy);
        }
        hook(Stage::Fenced)?;
        for db in [&history, &queue] {
            db.execute_batch("BEGIN")
                .map_err(|_| Refusal::SourceOpenFailed)?;
            let _: i64 = db
                .query_row("SELECT rootpage FROM sqlite_master LIMIT 1", [], |r| {
                    r.get(0)
                })
                .map_err(|_| Refusal::WitnessMismatch)?;
        }
        let witness = crate::history::delivery::sidecar::snapshot_witness(
            &history,
            &queue,
            &input.config.job_id,
            &input.config.delivery_account,
        )
        .map_err(|_| Refusal::WitnessMismatch)?;
        let bytes = pinned_bytes(&history, &queue, args.max_source_bytes)?;
        input.recheck(args)?;
        queue_write
            .execute_batch("ROLLBACK")
            .map_err(|_| Refusal::SourceOpenFailed)?;
        history_write
            .execute_batch("ROLLBACK")
            .map_err(|_| Refusal::SourceOpenFailed)?;
        drop(queue_write);
        drop(history_write);
        hook(Stage::Released)?;
        Ok(Self {
            history,
            queue,
            witness,
            bytes,
        })
    }
}

fn pinned_bytes(history: &Connection, queue: &Connection, maximum: u64) -> Result<u64> {
    let mut bytes = 0u64;
    for db in [history, queue] {
        let pages: u64 = db
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .map_err(|_| Refusal::MetadataFailed)?;
        let size: u64 = db
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .map_err(|_| Refusal::MetadataFailed)?;
        bytes = bytes
            .checked_add(pages.checked_mul(size).ok_or(Refusal::ByteLimit)?)
            .ok_or(Refusal::ByteLimit)?;
    }
    if bytes > maximum {
        return Err(Refusal::ByteLimit);
    }
    Ok(bytes)
}
