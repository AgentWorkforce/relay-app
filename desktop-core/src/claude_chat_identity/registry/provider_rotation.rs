//! Only a validated provider change may carry its still-current unissued ticket.
use super::*;

impl Registry {
    /// Called under Runtime's selection lock, after current profile/scope checks.
    /// The entries lock serializes the check+epoch transition with issue/invalidate.
    /// Cancellation, connection/queue state and both original deadlines stay shared.
    pub(in crate::claude_chat_identity) fn rotate_provider(
        &self,
        own: Option<&Reservation>,
    ) -> bool {
        let Ok(mut entries) = self.entries.lock() else {
            return false;
        };
        let now = Instant::now();
        if own.is_some_and(|ticket| {
            !Arc::ptr_eq(&ticket.epoch, &self.epoch)
                || !ticket.is_current(now)
                || ticket.issued.load(Ordering::SeqCst)
                || ticket.consumed.load(Ordering::SeqCst)
        }) {
            return false;
        }
        let generation = self.epoch.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        entries.clear();
        if let Some(ticket) = own {
            ticket.generation.store(generation, Ordering::SeqCst);
        }
        true
    }
}

#[cfg(test)]
mod tests;
