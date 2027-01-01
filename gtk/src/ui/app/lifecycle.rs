//! Window setup and app shutdown.
use super::*;

impl App {
    pub(super) fn retry_core(&self) {
        self.update_state(|state| state.core_error = None);
        self.show_loading(None);
        if self.inner.bridge.attach_only() {
            self.inner.bridge.restart();
        } else {
            let service = self.inner.service.clone();
            self.blocking(move || service.start(), |app, _| app.inner.bridge.restart());
        }
    }


    pub(super) fn prepare_window(&self) {
        self.prepare_zoom();
        self.read_chats_when_active();
    }

    /// Stops following the core. The core keeps agents connected after
    /// the app quits unless the person turned that off.
    pub fn shutdown(&self) {
        let keep_core = self.inner.bridge.attach_only() || self.prefs().keeps_agents_connected_after_quit();
        self.inner
            .runtime
            .block_on(self.inner.bridge.quit(keep_core));
        if !keep_core {
            // The explicit quit preference stops this session's service,
            // while Open at login still governs the next login.
            let service = self.inner.service.clone();
            self.inner.runtime.block_on(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    if service.state().active {
                        service.stop()
                    } else {
                        Ok(())
                    }
                })
                .await;
            });
        }
    }
}
