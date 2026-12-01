use super::*;
use rusqlite::{
    backup::{Backup, StepResult},
    Connection,
};

pub(super) fn receipt(work: &Path, value: &Receipt) -> Result<()> {
    let next = work.join("snapshot-receipt.next");
    let mut file = private_file(&next)?;
    serde_json::to_writer(&mut file, value).map_err(|_| Refusal::ReceiptFailed)?;
    file.write_all(b"\n").map_err(|_| Refusal::ReceiptFailed)?;
    file.sync_all().map_err(|_| Refusal::ReceiptFailed)?;
    drop(file);
    fs::rename(next, work.join("snapshot-receipt.json")).map_err(|_| Refusal::ReceiptFailed)?;
    sync_directory(work)
}

pub(super) fn sync_directory(path: &Path) -> Result<()> {
    let file = private_directory_handle(path)?;
    file.sync_all().map_err(|_| Refusal::SealFailed)
}

#[cfg(unix)]
fn private_directory_handle(path: &Path) -> Result<File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    absolute_without_links(path)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_DIRECTORY | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| Refusal::UnsafePath)?;
    let opened = file.metadata().map_err(|_| Refusal::MetadataFailed)?;
    let named = fs::symlink_metadata(path).map_err(|_| Refusal::MetadataFailed)?;
    if !opened.is_dir()
        || !named.is_dir()
        || named.file_type().is_symlink()
        || opened.uid() != nix::unistd::geteuid().as_raw()
        || opened.mode() & 0o077 != 0
        || (opened.dev(), opened.ino()) != (named.dev(), named.ino())
    {
        return Err(Refusal::UnsafePath);
    }
    Ok(file)
}

#[cfg(not(unix))]
fn private_directory_handle(_: &Path) -> Result<File> {
    Err(Refusal::UnsupportedPlatform)
}

fn backup(
    source: &Connection,
    path: &Path,
    args: &Options,
    input: &Input,
    guard: &guards::Lifetime,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
    hook: &mut dyn FnMut(Stage) -> Result<()>,
) -> Result<()> {
    // Destination exists privately before SQLite opens it; source never uses CREATE.
    drop(private_file(path)?);
    let mut destination = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| Refusal::CopyFailed)?;
    destination
        .busy_timeout(Duration::from_millis(50))
        .map_err(|_| Refusal::CopyFailed)?;
    {
        let backup = Backup::new(source, &mut destination).map_err(|_| Refusal::CopyFailed)?;
        loop {
            budget.check(args, input, guard, cancelled)?;
            budget.step(args)?;
            let result = backup.step(64).map_err(|_| Refusal::CopyFailed)?;
            hook(Stage::Step)?;
            budget.check(args, input, guard, cancelled)?;
            match result {
                StepResult::Done => break,
                StepResult::More => {}
                _ => return Err(Refusal::LockBusy),
            }
        }
    }
    // Destination-only normalization makes the sealed pair standalone. Never
    // checkpoint, truncate, change journalmode or migrate the SOURCE handles.
    let mode: String = destination
        .pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))
        .map_err(|_| Refusal::CopyFailed)?;
    if mode != "delete" {
        return Err(Refusal::CopyFailed);
    }
    destination.close().map_err(|_| Refusal::CopyFailed)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        match fs::symlink_metadata(format!("{}{suffix}", path.display())) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Refusal::CopyFailed),
        }
    }
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| Refusal::CopyFailed)
}

#[cfg(unix)]
fn fingerprint_copy(
    file: &mut File,
    args: &Options,
    input: &Input,
    guard: &guards::Lifetime,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
) -> Result<FileSeal> {
    let bytes = file.metadata().map_err(|_| Refusal::MetadataFailed)?.len();
    if bytes > args.max_source_bytes {
        return Err(Refusal::ByteLimit);
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut read = 0u64;
    loop {
        budget.basic(cancelled)?;
        let n = file.read(&mut buffer).map_err(|_| Refusal::CopyFailed)?;
        if n == 0 {
            break;
        }
        read = read.checked_add(n as u64).ok_or(Refusal::ByteLimit)?;
        if read > bytes {
            return Err(Refusal::SourceChanged);
        }
        hash.update(&buffer[..n]);
        if read % (4 * 1024 * 1024) < 64 * 1024 {
            budget.check(args, input, guard, cancelled)?;
        }
    }
    if read != bytes {
        return Err(Refusal::SourceChanged);
    }
    Ok(FileSeal {
        bytes,
        sha256: format!("{:x}", hash.finalize()),
    })
}

#[cfg(unix)]
fn seal_pair(
    pair: &Path,
    args: &Options,
    input: &Input,
    guard: &guards::Lifetime,
    budget: &mut Budget,
    cancelled: &dyn Fn() -> bool,
) -> Result<String> {
    use std::os::unix::fs::PermissionsExt;
    let mut seals = Vec::new();
    for name in [HISTORY, QUEUE] {
        let path = pair.join(name);
        let mut file = admission::existing_file(&path, true)?;
        seals.push(fingerprint_copy(
            &mut file, args, input, guard, budget, cancelled,
        )?);
        file.sync_all().map_err(|_| Refusal::SealFailed)?;
        file.set_permissions(fs::Permissions::from_mode(0o400))
            .map_err(|_| Refusal::SealFailed)?;
        file.sync_all().map_err(|_| Refusal::SealFailed)?;
    }
    let seal = Seal {
        protocol: 1,
        purpose: "offline_storage_qa".into(),
        state: "sealed".into(),
        provenance: "unqualified_offline_copy".into(),
        history: seals.remove(0),
        delivery_queue: seals.remove(0),
    };
    let bytes = serde_json::to_vec(&seal).map_err(|_| Refusal::SealFailed)?;
    let mut file = private_file(&pair.join(SEAL)).map_err(|_| Refusal::SealFailed)?;
    file.write_all(&bytes).map_err(|_| Refusal::SealFailed)?;
    file.sync_all().map_err(|_| Refusal::SealFailed)?;
    file.set_permissions(fs::Permissions::from_mode(0o400))
        .map_err(|_| Refusal::SealFailed)?;
    file.sync_all().map_err(|_| Refusal::SealFailed)?;
    drop(file);
    // Keep the private stage directory writable until it has been moved:
    // macOS refuses renaming a 0500 directory (updating its parent link).
    // The strict input reader refuses this still-0700 directory.
    sync_directory(pair)?;
    Ok(digest(&bytes))
}

pub(super) fn finish_pair(directory: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = private_directory_handle(directory)?;
        file.set_permissions(fs::Permissions::from_mode(0o500))
            .map_err(|_| Refusal::SealFailed)?;
        file.sync_all().map_err(|_| Refusal::PublicationUncertain)
    }
    #[cfg(not(unix))]
    {
        let _ = directory;
        Err(Refusal::UnsupportedPlatform)
    }
}
#[cfg(not(unix))]
fn seal_pair(
    _: &Path,
    _: &Options,
    _: &Input,
    _: &guards::Lifetime,
    _: &mut Budget,
    _: &dyn Fn() -> bool,
) -> Result<String> {
    Err(Refusal::UnsupportedPlatform)
}

pub(super) fn produce(
    args: &Options,
    work: &Path,
    input: &Input,
    guard: &guards::Lifetime,
    budget: &mut Budget,
    value: &mut Receipt,
    cancelled: &dyn Fn() -> bool,
    hook: &mut dyn FnMut(Stage) -> Result<()>,
) -> Result<()> {
    receipt(work, value)?;
    let pinned = guards::Pinned::open(args, input, hook)?;
    budget.check(args, input, guard, cancelled)?;
    value.source_bytes = pinned.bytes;
    value.witness = Some(pinned.witness.clone());
    let needed = args
        .min_free_bytes
        .checked_add(pinned.bytes)
        .ok_or(Refusal::SpaceBudget)?;
    if fs2::available_space(work).map_err(|_| Refusal::SpaceBudget)? < needed {
        return Err(Refusal::SpaceBudget);
    }
    let pair = work.join("pair");
    create_private_dir(&pair)?;
    value.phase = "copying".into();
    receipt(work, value)?;
    backup(
        &pinned.history,
        &pair.join(HISTORY),
        args,
        input,
        guard,
        budget,
        cancelled,
        hook,
    )?;
    backup(
        &pinned.queue,
        &pair.join(QUEUE),
        args,
        input,
        guard,
        budget,
        cancelled,
        hook,
    )?;
    // Close old snapshots before a fresh final cut/witness. Lifecycle guards
    // remain held. Data/ACK advancement is expected; phase/scope drift is not.
    let expected = pinned.witness.clone();
    drop(pinned);
    let current = guards::Pinned::open(args, input, &mut |_| Ok(()))?;
    if current.witness != expected {
        return Err(Refusal::WitnessMismatch);
    }
    drop(current);
    budget.check(args, input, guard, cancelled)?;
    hook(Stage::BeforeSeal)?;
    budget.check(args, input, guard, cancelled)?;
    value.seal_sha256 = Some(seal_pair(&pair, args, input, guard, budget, cancelled)?);
    budget.check(args, input, guard, cancelled)?;
    value.backup_steps = budget.steps;
    value.wal_peak_bytes = budget.peak_wal;
    // On disk this is prepared/unqualified, not a claim that the subsequent
    // directory publication survived. Exit0 + external immutable receipt is
    // required; a lost/error result never becomes authority from JSON alone.
    value.phase = "prepared".into();
    receipt(work, value)?;
    sync_directory(work)?;
    Ok(())
}
