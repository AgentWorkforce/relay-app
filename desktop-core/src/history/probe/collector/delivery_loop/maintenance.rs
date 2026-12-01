//! A maintenance request closes admission without blocking on network work.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    RwLock, RwLockReadGuard, RwLockWriteGuard,
};

#[derive(Default)]
pub(super) struct Maintenance {
    lock: RwLock<()>,
    requested: AtomicBool,
}
impl Maintenance {
    pub(super) fn read(&self) -> Option<RwLockReadGuard<'_, ()>> {
        if self.requested() {
            return None;
        }
        let permit = self.lock.try_read().ok()?;
        // Close the race with a request made during acquisition.
        (!self.requested()).then_some(permit)
    }
    pub(super) fn request(&self) {
        self.requested.store(true, Ordering::SeqCst);
    }
    pub(super) fn requested(&self) -> bool {
        self.requested.load(Ordering::SeqCst)
    }
    pub(super) fn write(&self) -> Option<RwLockWriteGuard<'_, ()>> {
        self.lock.try_write().ok()
    }
    pub(super) fn completed(&self) {
        self.requested.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_request_stops_new_passes_until_the_existing_pass_drains() {
        let maintenance = Maintenance::default();
        let old = maintenance.read().unwrap();
        maintenance.request();
        for _ in 0..100 {
            assert!(maintenance.read().is_none());
            assert!(maintenance.write().is_none());
        }
        drop(old);
        let compact = maintenance.write().unwrap();
        assert!(maintenance.read().is_none());
        maintenance.completed();
        assert!(maintenance.read().is_none());
        drop(compact);
        assert!(maintenance.read().is_some());
    }
}
