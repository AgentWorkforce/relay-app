//! Desktop-only code requirements shared by native provider integrations.
//! Filesystem identity is checked separately; a matching path is not a seal.
use std::path::Path;
#[cfg(target_os = "macos")]
pub(crate) fn static_valid(path: &Path, directory: bool, requirement: &str) -> bool {
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    let Some(url) = core_foundation::url::CFURL::from_path(path, directory) else {
        return false;
    };
    let Ok(code) = SecStaticCode::from_path(&url, Flags::NONE) else {
        return false;
    };
    let Ok(requirement) = requirement.parse::<SecRequirement>() else {
        return false;
    };
    code.check_validity(Flags::STRICT_VALIDATE, &requirement)
        .is_ok()
}
#[cfg(not(target_os = "macos"))]
pub(crate) fn static_valid(_path: &Path, _directory: bool, _requirement: &str) -> bool {
    false
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_files_invalid_requirements_and_missing_processes_never_validate() {
        assert!(!static_valid(
            Path::new("/no-such-relay-signature-test"),
            false,
            "not a code requirement"
        ));
    }
}
