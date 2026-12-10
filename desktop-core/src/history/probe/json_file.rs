//! Durable JSON status and config files in a collector directory.

use anyhow::{Context, Result};
use serde::Serialize;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use super::private_directory;

pub(crate) fn save_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write_json(path, value, |file| file.sync_all())
}
/// [`save_json`] for the status the collector rewrites on every pass:
/// `progress.json`, `cycle.json` and `capture-diagnostic.json`. They are
/// flushed through the filesystem before they replace the old file, as the
/// store's own SQLite commits are, but not through the drive's write cache.
/// On macOS `File::sync_all` is `F_FULLFSYNC`, a flush of the whole drive
/// cache that takes about 5 ms and holds up every other write to the volume
/// while it runs, the capture and delivery commits beside it included; two
/// or three a pass were most of the delivery loop's time outside the drain.
/// Elsewhere `sync_all` is already `fsync`. A power loss can lose the last
/// such write, which the next pass replaces; readers already treat a missing
/// or unreadable status file as no report.
pub(super) fn save_status_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write_json(path, value, flush_to_filesystem)
}
/// Write `value` to a private temporary file beside `path`, make it durable
/// with `flush`, and rename it into place.
fn write_json(
    path: &Path,
    value: &impl Serialize,
    flush: impl FnOnce(&fs::File) -> io::Result<()>,
) -> Result<()> {
    private_directory(path.parent().context("missing parent")?)?;
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    let mut writer = io::BufWriter::new(&mut temporary);
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    drop(writer);
    flush(temporary.as_file())?;
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
}
#[cfg(target_os = "macos")]
fn flush_to_filesystem(file: &fs::File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: `fsync` only reads the descriptor, which `file` keeps open.
    if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
#[cfg(not(target_os = "macos"))]
fn flush_to_filesystem(file: &fs::File) -> io::Result<()> {
    file.sync_all()
}
