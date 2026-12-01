//! Explicit offline input admission and bounded copy IO.
use super::*;

fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub(super) fn validate(args: &CopyArgs) -> Result<Seal> {
    if !is_hash(&args.expected_seal_sha256) || args.max_total_bytes == 0 {
        return Err(Refusal::InvalidArguments);
    }
    absolute_without_links(&args.snapshot_dir)?;
    sealed_directory(
        &fs::symlink_metadata(&args.snapshot_dir).map_err(|_| Refusal::UnsafeSource)?,
    )?;
    exact_contents(&args.snapshot_dir)?;
    let seal = read_seal(args)?;
    let total = seal
        .history
        .bytes
        .checked_add(seal.delivery_queue.bytes)
        .ok_or(Refusal::ByteLimit)?;
    if total > args.max_total_bytes {
        return Err(Refusal::ByteLimit);
    }
    for (name, expected) in [(HISTORY, &seal.history), (QUEUE, &seal.delivery_queue)] {
        if expected.bytes == 0 || !is_hash(&expected.sha256) {
            return Err(Refusal::InvalidSeal);
        }
        let mut source = source_file(&args.snapshot_dir.join(name))?;
        // Refuse a dishonest size before reading beyond the caller's ceiling.
        if source.metadata().map_err(|_| Refusal::UnsafeSource)?.len() != expected.bytes
            || fingerprint(&mut source)? != *expected
        {
            return Err(Refusal::SealMismatch);
        }
    }
    Ok(seal)
}

// Admission failures retain their precise refusal. Once admitted, any failed
// revalidation describes a changed source, including changed bytes or modes.
pub(super) fn validate_unchanged(args: &CopyArgs, expected: &Seal) -> Result<()> {
    if validate(args).map_err(|_| Refusal::SourceChanged)? != *expected {
        return Err(Refusal::SourceChanged);
    }
    Ok(())
}

fn exact_contents(directory: &Path) -> Result<()> {
    let mut names = fs::read_dir(directory)
        .map_err(|_| Refusal::UnsafeSource)?
        .map(|entry| {
            entry
                .map(|entry| entry.file_name())
                .map_err(|_| Refusal::UnsafeSource)
        })
        .collect::<Result<Vec<_>>>()?;
    names.sort();
    let mut expected = [SEAL, HISTORY, QUEUE].map(std::ffi::OsString::from);
    expected.sort();
    // WAL/SHM/journals, lock files, installed configs and partial work are refused.
    if names != expected {
        return Err(Refusal::UnsafeSource);
    }
    Ok(())
}

fn read_seal(args: &CopyArgs) -> Result<Seal> {
    let mut file = source_file(&args.snapshot_dir.join(SEAL))?;
    if file.metadata().map_err(|_| Refusal::UnsafeSource)?.len() > MAX_SEAL {
        return Err(Refusal::InvalidSeal);
    }
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_SEAL + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Refusal::InvalidSeal)?;
    if bytes.len() > MAX_SEAL as usize || digest(&bytes) != args.expected_seal_sha256 {
        return Err(Refusal::SealMismatch);
    }
    let seal: Seal = serde_json::from_slice(&bytes).map_err(|_| Refusal::InvalidSeal)?;
    if seal.protocol != 1
        || seal.purpose != "offline_storage_qa"
        || seal.state != "sealed"
        || seal.provenance != "unqualified_offline_copy"
    {
        return Err(Refusal::InvalidSeal);
    }
    Ok(seal)
}

pub(super) fn validate_work_path(args: &CopyArgs) -> Result<()> {
    let parent = args.work_dir.parent().ok_or(Refusal::UnsafePath)?;
    absolute_without_links(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = fs::metadata(parent).map_err(|_| Refusal::UnsafePath)?;
        if metadata.mode() & 0o077 != 0 || metadata.uid() != nix::unistd::geteuid().as_raw() {
            return Err(Refusal::UnsafePath);
        }
    }
    if args.work_dir.file_name().is_none()
        || args
            .work_dir
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || args.work_dir.starts_with(&args.snapshot_dir)
        || args.snapshot_dir.starts_with(&args.work_dir)
    {
        return Err(Refusal::UnsafePath);
    }
    if fs::symlink_metadata(&args.work_dir).is_ok() {
        return Err(Refusal::WorkExists);
    }
    Ok(())
}

pub(super) fn absolute_without_links(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(Refusal::UnsafePath);
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        if matches!(component, Component::ParentDir | Component::CurDir) {
            return Err(Refusal::UnsafePath);
        }
        current.push(component);
        let meta = fs::symlink_metadata(&current).map_err(|_| Refusal::UnsafePath)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(Refusal::UnsafePath);
        }
    }
    Ok(())
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn fingerprint(file: &mut File) -> Result<FileSeal> {
    let bytes = file.metadata().map_err(|_| Refusal::UnsafeSource)?.len();
    let mut hash = Sha256::new();
    let read =
        std::io::copy(&mut file.take(bytes + 1), &mut hash).map_err(|_| Refusal::CopyFailed)?;
    if read != bytes {
        return Err(Refusal::SourceChanged);
    }
    Ok(FileSeal {
        bytes,
        sha256: format!("{:x}", hash.finalize()),
    })
}

pub(super) fn copy_file(from: &Path, to: &Path, expected: &FileSeal) -> Result<()> {
    let mut source = source_file(from).map_err(|_| Refusal::SourceChanged)?;
    let mut output = private_file(to)?;
    let bytes = std::io::copy(
        &mut Read::by_ref(&mut source).take(expected.bytes + 1),
        &mut output,
    )
    .map_err(|_| Refusal::CopyFailed)?;
    output.sync_all().map_err(|_| Refusal::CopyFailed)?;
    drop(output);
    let mut copy = File::open(to).map_err(|_| Refusal::CopyFailed)?;
    if bytes != expected.bytes || fingerprint(&mut copy)? != *expected {
        return Err(Refusal::SourceChanged);
    }
    Ok(())
}

pub(super) fn write_receipt(directory: &Path, receipt: &Receipt) -> Result<()> {
    // Atomic replace inside our private, newly created workspace. An interrupted
    // write leaves the last non-complete phase, never a false success seal.
    let path = directory.join("offline-qa.next");
    let mut file = private_file(&path)?;
    serde_json::to_writer(&mut file, receipt).map_err(|_| Refusal::ReceiptFailed)?;
    file.write_all(b"\n").map_err(|_| Refusal::ReceiptFailed)?;
    file.sync_all().map_err(|_| Refusal::ReceiptFailed)?;
    drop(file);
    fs::rename(path, directory.join(STATE)).map_err(|_| Refusal::ReceiptFailed)
}

#[cfg(unix)]
pub(super) fn platform_supported() -> Result<()> {
    Ok(())
}
#[cfg(not(unix))]
pub(super) fn platform_supported() -> Result<()> {
    Err(Refusal::UnsupportedPlatform)
}

#[cfg(unix)]
fn sealed_directory(meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if !meta.is_dir()
        || meta.mode() & 0o777 != 0o500
        || meta.uid() != nix::unistd::geteuid().as_raw()
    {
        return Err(Refusal::UnsafeSource);
    }
    Ok(())
}
#[cfg(not(unix))]
fn sealed_directory(_: &fs::Metadata) -> Result<()> {
    platform_supported()
}

fn source_file(path: &Path) -> Result<File> {
    let before = fs::symlink_metadata(path).map_err(|_| Refusal::UnsafeSource)?;
    if !before.is_file() || before.file_type().is_symlink() {
        return Err(Refusal::UnsafeSource);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| Refusal::UnsafeSource)?;
    let meta = file.metadata().map_err(|_| Refusal::UnsafeSource)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o777 != 0o400
            || meta.nlink() != 1
            || meta.uid() != nix::unistd::geteuid().as_raw()
        {
            return Err(Refusal::UnsafeSource);
        }
    }
    if !meta.is_file() {
        return Err(Refusal::UnsafeSource);
    }
    Ok(file)
}

pub(super) fn private_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| Refusal::CopyFailed)
}

pub(super) fn create_private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(not(unix))]
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            Refusal::WorkExists
        } else {
            Refusal::UnsafePath
        }
    })
}
