use super::*;
use crate::devin_dispatch::helper::launch::enforcement::after_check;
use std::{cell::Cell, os::unix::process::ExitStatusExt};

fn output(code: i32, build: &[u8], stderr: &[u8]) -> io::Result<Output> {
    Ok(Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: build.into(),
        stderr: stderr.into(),
    })
}
fn profile(version: Version, native_arm64: bool, build: io::Result<Output>) -> io::Result<()> {
    validate_version(version, native_arm64)?;
    validate_build(build)
}
fn refuses_before_target(result: io::Result<()>) {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("unqualified-target-must-not-run");
    let launched = Cell::new(false);
    let error = after_check(result, || {
        launched.set(true);
        std::fs::write(&marker, b"executed")
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert!(!launched.get());
    assert!(!marker.exists());
}
#[test]
fn only_the_exact_proven_version_build_and_native_process_profile_matches() {
    assert!(profile((26, 5, 2), true, output(0, b"25F84\n", b"")).is_ok());
    for version in [
        (15, 8, 3),
        (26, 5, 1),
        (26, 5, 3),
        (26, 6, 0),
        (27, 2, 0),
        (0, 0, 0),
    ] {
        refuses_before_target(profile(version, true, output(0, QUALIFIED_BUILD, b"")));
    }
    // false represents either a native Intel slice or an x86_64 Rosetta
    // slice; the product passes only its compiler-defined architecture.
    refuses_before_target(profile(
        QUALIFIED_VERSION,
        false,
        output(0, QUALIFIED_BUILD, b""),
    ));
}
#[test]
fn build_suffixes_unknown_builds_and_uncertain_reads_cannot_admit() {
    for build in [
        b"".as_slice(),
        b"25F84",
        b"25F84a\n",
        b"25F84\nextra\n",
        b"25f84\n",
        b"26B8119\n",
        b"24H241\n",
    ] {
        refuses_before_target(profile(QUALIFIED_VERSION, true, output(0, build, b"")));
    }
    refuses_before_target(profile(
        QUALIFIED_VERSION,
        true,
        output(1, QUALIFIED_BUILD, b""),
    ));
    refuses_before_target(profile(
        QUALIFIED_VERSION,
        true,
        output(0, QUALIFIED_BUILD, b"warning"),
    ));
    for kind in [
        io::ErrorKind::NotFound,
        io::ErrorKind::PermissionDenied,
        io::ErrorKind::TimedOut,
        io::ErrorKind::Other,
    ] {
        refuses_before_target(profile(
            QUALIFIED_VERSION,
            true,
            Err(io::Error::new(kind, "injected build evidence failure")),
        ));
    }
}
