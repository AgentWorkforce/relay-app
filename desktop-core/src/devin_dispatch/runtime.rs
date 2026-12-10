//! The tested Devin Desktop channel. Presence is cheap; signatures are checked
//! when setup or the authenticated managed route actually starts local work.
use std::path::{Path, PathBuf};
pub const APP_REQUIREMENT:&str="anchor apple generic and identifier \"com.exafunction.windsurf\" and certificate leaf[subject.OU] = \"83Z2LHX6XW\"";
pub const NATIVE_REQUIREMENT:&str="anchor apple generic and identifier \"com.exafunction.windsurf.helper\" and certificate leaf[subject.OU] = \"83Z2LHX6XW\"";
pub const CLI_REQUIREMENT:&str="anchor apple generic and identifier \"devin\" and certificate leaf[subject.OU] = \"83Z2LHX6XW\"";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub native: PathBuf,
    pub version: String,
}
impl Runtime {
    pub fn signed(&self) -> bool {
        crate::code_signing::static_valid(&self.bundle, true, APP_REQUIREMENT)
            && crate::code_signing::static_valid(&self.executable, false, CLI_REQUIREMENT)
            && crate::code_signing::static_valid(&self.native, false, NATIVE_REQUIREMENT)
    }
}
#[cfg(target_os = "macos")]
pub fn locate(home: &Path) -> Option<Runtime> {
    for bundle in [
        PathBuf::from("/Applications/Devin.app"),
        home.join("Applications/Devin.app"),
    ] {
        if let Some(runtime) = at(&bundle) {
            return Some(runtime);
        }
    }
    None
}
#[cfg(not(target_os = "macos"))]
pub fn locate(_home: &Path) -> Option<Runtime> {
    None
}
#[cfg(target_os = "macos")]
fn at(bundle: &Path) -> Option<Runtime> {
    use core_foundation::{bundle::CFBundle, string::CFString};
    let url = core_foundation::url::CFURL::from_path(bundle, true)?;
    let app = CFBundle::new(url)?;
    let info = app.info_dictionary();
    let field = |key: &str| {
        info.find(CFString::new(key))
            .and_then(|v| v.downcast::<CFString>())
            .map(|v| v.to_string())
    };
    if field("CFBundleIdentifier")?.as_str() != "com.exafunction.windsurf" {
        return None;
    }
    let version = field("CFBundleShortVersionString")?;
    let parts: Vec<u32> = version
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if parts.as_slice() < [3, 17, 16].as_slice() {
        return None;
    }
    let executable = bundle.join("Contents/Resources/app/extensions/windsurf/devin/bin/devin");
    let native = bundle
        .join("Contents/Frameworks/Devin Helper (Plugin).app/Contents/MacOS/Devin Helper (Plugin)");
    (executable.is_file() && native.is_file()).then(|| Runtime {
        bundle: bundle.into(),
        executable,
        native,
        version,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_bundle_has_no_compatible_runtime() {
        assert!(at(Path::new("/no-such-relay-devin-bundle")).is_none());
    }
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "manual read-only proof against this computer's installed Devin"]
    fn installed_devin_seals_match_the_native_app_and_bundled_cli() {
        let runtime =
            locate(Path::new("/nonexistent-user-home")).expect("installed compatible Devin");
        assert!(runtime.signed());
    }
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn unsupported_platforms_offer_no_registry_activation() {
        assert!(locate(Path::new("/irrelevant")).is_none());
    }
}
