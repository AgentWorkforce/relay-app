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

impl Scheduler<'_> {
    pub(super) fn hot(&mut self) {
        let previous = self.context.last;
        let mut attempted = HashSet::new();
        let mut took = Duration::ZERO;
        // Keep the prior eight-path throughput per ordinary pacing window,
        // but isolate each acquisition so a refused path cannot hide siblings.
        for _ in 0..8 {
            if stopping(self.context.cancelled) { break; }
            let Some(pending) = self.owed.as_ref() else { break; };
            let Some(path) = self.selection.next(pending, &self.recent_hot, &attempted) else { break; };
            let first = attempted.is_empty();
            attempted.insert(path.clone());
            let keep_going = self.hot_paths(vec![path], false, first);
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
