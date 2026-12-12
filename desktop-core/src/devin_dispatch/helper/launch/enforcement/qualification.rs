//! An explicit policy allowlist of proven runtime profiles, not a range or
//! an AMFI attestation. Only final-guard enforcing proof adds a profile.
use super::{run, unavailable, Tool, ToolKind};
use objc2_foundation::NSProcessInfo;
use std::{io, process::Output};

type Version = (isize, isize, isize);
const QUALIFIED_VERSION: Version = (26, 5, 2);
const QUALIFIED_BUILD: &[u8] = b"25F84\n";

pub(super) fn check() -> io::Result<()> {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    // Compile architecture is the running Mach-O slice. Intel and Rosetta
    // x86_64 processes cannot be admitted by an arm64 hardware/uname claim.
    validate_version(
        (
            version.majorVersion,
            version.minorVersion,
            version.patchVersion,
        ),
        cfg!(target_arch = "aarch64"),
    )?;
    let tool = Tool::validate(ToolKind::SwVers)?;
    validate_build(run(ToolKind::SwVers))?;
    tool.recheck()
}
fn validate_version(version: Version, native_arm64: bool) -> io::Result<()> {
    if !native_arm64 || version != QUALIFIED_VERSION {
        return Err(unavailable(
            "this macOS version and process architecture have not been qualified",
        ));
    }
    Ok(())
}
fn validate_build(output: io::Result<Output>) -> io::Result<()> {
    let output =
        output.map_err(|_| unavailable("the macOS qualification build could not be verified"))?;
    if !output.status.success() || !output.stderr.is_empty() || output.stdout != QUALIFIED_BUILD {
        return Err(unavailable("this macOS build has not been qualified"));
    }
    Ok(())
}
#[cfg(test)]
mod tests;
