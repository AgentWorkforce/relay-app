//! A bounded ordinary capture window, with singleton failure isolation.
use super::*;

// Coarse store/permission refusals end this window conservatively; the
// rotated path remains owed for a later window, even if the fault is local.
pub(super) fn continue_window<T>(outcome: &anyhow::Result<Option<T>>) -> bool {
    match outcome {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(error) => !matches!(collector::capture_error_class(error),
            "cancelled" | "sync_locked" | "database_busy" | "disk_full" |
            "database_corrupt" | "database_unavailable" | "permission_denied"),
    }
}

// One-window metadata hint only, never SDK identity, an ACK or snapshot
// authority. No locator is removed merely because another identifies alike.
#[cfg(unix)]
#[derive(Hash, PartialEq, Eq)]
struct SelectorFile { device: u64, inode: u64 }
#[cfg(windows)]
type SelectorFile = same_file::Handle;
#[cfg(not(any(unix, windows)))]
type SelectorFile = ();

#[cfg(unix)]
fn selector_file(path: &Path) -> Option<SelectorFile> {
    use std::os::unix::fs::MetadataExt;
    // Do not open a path that changed into a FIFO/device after admission.
    let metadata = std::fs::metadata(path).ok()?;
    (metadata.is_file() && metadata.ino() != 0).then(|| SelectorFile {
        device: metadata.dev(), inode: metadata.ino(),
    })
}

#[cfg(windows)]
fn selector_file(path: &Path) -> Option<SelectorFile> {
    if !identity_lookup_allowed(path) { return None; }
    same_file::Handle::from_path(path).ok()
}

#[cfg(not(any(unix, windows)))]
fn selector_file(_path: &Path) -> Option<SelectorFile> { None }

#[cfg(windows)]
fn identity_lookup_allowed(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    // In particular, never open a stopped WSL share merely to identify it.
    // Its normal capture path retains the existing running/named-root guard.
    !matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)
            | Prefix::DeviceNS(..) | Prefix::Verbatim(..)))
}


impl Scheduler<'_> {
    pub(super) fn hot(&mut self) {
        let previous = self.context.last;
        let mut attempted = HashSet::new();
        let mut completed_files = HashSet::new();
        let mut took = Duration::ZERO;
        // Keep the prior eight-path throughput per ordinary pacing window,
        // but isolate each acquisition so a refused path cannot hide siblings.
        for _ in 0..8 {
            if stopping(self.context.cancelled) { break; }
            let Some(pending) = self.owed.as_ref() else { break; };
            let Some(path) = self.selection.next(pending, &self.recent_hot, &attempted) else { break; };
            let first = attempted.is_empty();
            attempted.insert(path.clone());
            // At most eight selected lookups, not an identity scan of the
            // whole backlog. Do not acknowledge or rewrite another locator.
            let file = selector_file(&path);
            if file.as_ref().is_some_and(|file| completed_files.contains(file)) { continue; }
            let keep_going = self.hot_paths(vec![path.clone()], false, first);
            // hot_paths removes this exact locator only after Ok(Some(_)).
            // A retained refusal must not suppress a healthy alias's attempt.
            if self.owed.as_ref().is_none_or(|pending| !pending.paths.contains(&path)) {
                completed_files.extend(file);
            }
            took = took.saturating_add(self.context.last.took);
            if !keep_going { break; }
        }
        if !attempted.is_empty() {
            // Charge the whole window's sweep cost, not only its last path.
            self.context.last.took = took;
            let options = self.options().clone();
            self.pacing.completed(previous, self.context.last, false, &options);
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_identity_does_not_coalesce_or_acknowledge_work() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("not-created.jsonl");
        assert!(selector_file(&missing).is_none());
        assert!(selector_file(&missing).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn special_files_have_unknown_selector_identity_without_being_opened() {
        let root = tempfile::tempdir().unwrap();
        let fifo = root.path().join("synthetic-fifo");
        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR).unwrap();
        assert!(selector_file(&fifo).is_none());
        assert!(selector_file(root.path()).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn network_and_device_locators_skip_selector_identity_io() {
        for path in [r"\\wsl.localhost\synthetic\history.jsonl",
                     r"\\server\share\history.jsonl",
                     r"\\?\UNC\server\share\history.jsonl",
                     r"\\.\synthetic-device"] {
            assert!(!identity_lookup_allowed(Path::new(path)));
        }
        assert!(identity_lookup_allowed(Path::new(r"C:\synthetic\history.jsonl")));
    }
}
