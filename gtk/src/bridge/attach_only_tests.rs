//! An external core belongs to its caller even when unavailable or incompatible.
use super::*;
use crate::fake_core::FakeCore;
use crate::service::{ServiceState, UserService};
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct CountService(AtomicUsize);
impl CountService {
    fn touched(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
impl UserService for CountService {
    fn state(&self) -> ServiceState {
        self.touched();
        ServiceState::default()
    }
    fn start(&self) -> ServiceStart {
        self.touched();
        ServiceStart::NotEnabled
    }
    fn set_start_at_login(&self, _: bool) -> Result<(), String> {
        self.touched();
        Ok(())
    }
    fn enable(&self) -> Result<(), String> {
        self.touched();
        Ok(())
    }
    fn stop(&self) -> Result<(), String> {
        self.touched();
        Ok(())
    }
    fn disable(&self) -> Result<(), String> {
        self.touched();
        Ok(())
    }
}

fn external(path: PathBuf) -> Bridge {
    Bridge::start(
        BridgeOptions::attached(path),
        &tokio::runtime::Handle::current(),
    )
    .0
}

#[test]
fn attach_only_options_leave_all_lifecycle_owners_absent() {
    let options = BridgeOptions::attached("core.sock".into());
    assert!(options.attach_only);
    assert!(options.host.is_none());
    assert!(options.service.is_none());
}

#[tokio::test]
async fn attach_only_missing_core_never_starts_a_service_or_host() {
    let (_directory, path) = tests::socket_directory();
    let service = Arc::new(CountService::default());
    // Even an inconsistent caller cannot give attach-only lifecycle authority.
    let options = BridgeOptions {
        socket: path,
        attach_only: true,
        host: Some(HostOptions::bundled(Some("must-not-run".into()))),
        service: Some(service.clone()),
    };
    let (bridge, _events) = Bridge::start(options, &tokio::runtime::Handle::current());
    let error = bridge.connect().await.err().expect("missing core");
    assert!(
        matches!(error, ConnectionError::Core(error) if error.message.contains("Attach-only mode"))
    );
    assert!(!bridge.hosting());
    assert!(bridge.inner.options.host.is_none());
    assert!(bridge.inner.options.service.is_none());
    bridge.restart();
    assert!(bridge.connect().await.is_err());
    bridge.quit(false).await;
    assert_eq!(service.0.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn attach_only_incompatible_core_is_not_asked_to_stop() {
    let (_directory, path) = tests::socket_directory();
    let core = FakeCore::start(&path).unwrap();
    core.speak_bridge_version(BRIDGE_VERSION + 1);
    let bridge = external(path);
    assert!(bridge.connect().await.is_err());
    assert!(!bridge.ask_core_to_stop().await);
    core.speak_bridge_version(BRIDGE_VERSION);
    assert!(bridge.connect().await.is_ok());
    bridge.quit(false).await;
    let mut connection = Connection::open(core.path()).await.unwrap();
    connection.greet().await.unwrap();
    core.stop().await;
}

#[tokio::test]
async fn attach_only_quit_and_release_preserve_a_recorded_external_core() {
    let (_directory, path) = tests::socket_directory();
    let core = FakeCore::start(&path).unwrap();
    let bridge = external(path.clone());
    bridge.connect().await.unwrap();
    // An old app's bookkeeping must not confer ownership on this run.
    std::fs::write(
        path.with_extension("left-running"),
        std::process::id().to_string(),
    )
    .unwrap();
    bridge.release_hosted().await;
    bridge.quit(false).await;
    let mut connection = Connection::open(&path).await.unwrap();
    connection.greet().await.unwrap();
    crate::host::forget_left_running(&path);
    core.stop().await;
}
