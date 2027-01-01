//! Delivers core answers and counts callbacks without keeping the app or its window alive.
use super::{App, CoreError, Method};
use gtk4::glib;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub(super) struct PendingCallback(Weak<Cell<usize>>);

impl PendingCallback {
    pub(super) fn start(count: &Rc<Cell<usize>>) -> Self {
        count.set(count.get() + 1);
        Self(Rc::downgrade(count))
    }
}

impl Drop for PendingCallback {
    fn drop(&mut self) {
        if let Some(count) = self.0.upgrade() {
            count.set(count.get() - 1);
        }
    }
}

impl App {
    /// Core-call callbacks still outstanding, including unnamed reads.
    /// The count ends after the callback runs, or if its future is dropped.
    pub fn pending_callbacks(&self) -> usize {
        self.inner.pending_callbacks.get()
    }

    /// Calls `M` on the core; `done` runs on the main thread with the
    /// answer.
    pub(in crate::ui) fn call<M>(
        &self,
        params: M::Params,
        done: impl FnOnce(&App, Result<M::Result, CoreError>) + 'static,
    ) where
        M: Method + 'static,
        M::Params: Send + 'static,
        M::Result: Send + 'static,
    {
        let pending = PendingCallback::start(&self.inner.pending_callbacks);
        let bridge = self.inner.bridge.clone();
        let answer = self
            .inner
            .runtime
            .spawn(async move { bridge.call::<M>(params).await });
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let _pending = pending;
            let result = answer
                .await
                .unwrap_or_else(|_| Err(CoreError::unavailable()));
            if let Some(app) = weak.upgrade() {
                done(&app, result);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callbacks_stay_pending_until_each_guard_drops() {
        let count = Rc::new(Cell::new(0));
        let first = PendingCallback::start(&count);
        let second = PendingCallback::start(&count);
        assert_eq!(count.get(), 2);
        drop(first);
        assert_eq!(count.get(), 1);
        drop(second);
        assert_eq!(count.get(), 0);
    }

    #[test]
    fn unwinding_a_callback_releases_its_count() {
        let count = Rc::new(Cell::new(0));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _pending = PendingCallback::start(&count);
            panic!("fixture callback failed");
        }));
        assert_eq!(count.get(), 0);
    }

    #[test]
    fn an_unpolled_callback_does_not_keep_the_owner_alive() {
        let count = Rc::new(Cell::new(0));
        let weak = Rc::downgrade(&count);
        let pending = PendingCallback::start(&count);
        let future = async move {
            let _pending = pending;
        };
        drop(count);
        assert!(weak.upgrade().is_none());
        drop(future);
    }
}
