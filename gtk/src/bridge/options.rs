//! Core attachment and lifecycle ownership chosen at launch.

use super::*;

/// Where the bridge finds the core and what it may start.
pub struct BridgeOptions {
    /// Never start, replace or stop a core, or manage its service.
    pub attach_only: bool,
    pub socket: PathBuf,
    /// `None`: only attach to a core someone else runs.
    pub host: Option<HostOptions>,
    /// Started, when enabled, before a core is hosted.
    pub service: Option<Arc<dyn UserService>>,
}

impl BridgeOptions {
    /// Attach to a separately managed core, including after reconnecting.
    pub fn attached(socket: PathBuf) -> BridgeOptions {
        BridgeOptions {
            socket,
            host: None,
            service: None,
            attach_only: true,
        }
    }

    /// `AGENT_RELAY_CORE_SOCKET` or `~/.agentworkforce/desktop/core.sock`,
    /// hosting the bundled core and starting the systemd unit.
    pub fn standard(
        home: &Path,
        env: impl Fn(&str) -> Option<String>,
        probe: Option<PathBuf>,
        service: Arc<dyn UserService>,
    ) -> anyhow::Result<BridgeOptions> {
        Ok(BridgeOptions {
            attach_only: false,
            socket: CorePaths::resolve(None, env, home)?.socket,
            host: Some(HostOptions::bundled(probe)),
            service: Some(service),
        })
    }
}
