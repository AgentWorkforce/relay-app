//! Bundled, process-private Inter typography. This never installs a user font.
#[cfg(not(windows))]
#[path = "fonts/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "fonts/windows.rs"]
mod platform;
use std::io::Write;
use std::sync::OnceLock;

pub(super) fn register() {
    static FONT: OnceLock<Result<tempfile::NamedTempFile, String>> = OnceLock::new();
    let result = FONT.get_or_init(|| {
        let mut file = tempfile::Builder::new()
            .prefix("agent-relay-font-")
            .suffix(".ttf")
            .tempfile()
            .map_err(|e| e.to_string())?;
        file.write_all(include_bytes!("../../../assets/fonts/Inter-Variable.ttf"))
            .map_err(|e| e.to_string())?;
        platform::load(file.path())?;
        Ok(file)
    });
    if let Err(error) = result {
        eprintln!("Agent Relay could not load its bundled font; using the system font: {error}");
    }
}
