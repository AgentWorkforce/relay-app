//! This build's version and Git revision, for the build scripts of the
//! packages whose executables report them (`probe/build.rs`, the app's
//! `gtk/app/build.rs`). The libraries are compiled without either, so their
//! build output is reused from one version to the next
//! (docs/workspace-layout.md, "Version stamping").

use super::build_version;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Identity {
    /// AGENT_RELAY_PROBE_VERSION, or `<newest release>-dev+<revision>`.
    pub version: String,
    /// This checkout's revision.
    pub revision: String,
}

fn git(repository: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// A Git file's absolute path, which Cargo needs for its watch. Git before
/// 2.31 has no `--path-format`, so its answer is made absolute here.
fn git_path(repository: &Path, name: &str) -> Option<PathBuf> {
    if let Some(path) = git(
        repository,
        &["rev-parse", "--path-format=absolute", "--git-path", name],
    ) {
        return Some(PathBuf::from(path));
    }
    let path = PathBuf::from(git(repository, &["rev-parse", "--git-path", name])?);
    Some(if path.is_absolute() {
        path
    } else {
        repository.join(path)
    })
}

/// Reads the identity of the build in `repository` (this checkout's root)
/// and tells Cargo what changes it: AGENT_RELAY_PROBE_VERSION, Git's HEAD
/// and its ref, and, for a development build, CHANGELOG.md.
pub fn identity(repository: &Path) -> Identity {
    println!("cargo:rerun-if-env-changed=AGENT_RELAY_PROBE_VERSION");
    // The revision depends on HEAD and its ref, not the staging index.
    // Resolved through git so a linked worktree tracks its own HEAD.
    if let Some(path) = git_path(repository, "HEAD") {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    if let Some(reference) = git(repository, &["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git_path(repository, &reference) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let revision =
        git(repository, &["rev-parse", "--short=12", "HEAD"]).unwrap_or_else(|| "unknown".into());
    // A release passes its full version. A development build is the newest
    // `## v` release in CHANGELOG.md, `-dev`, and the revision as build
    // metadata: it orders below the next release, and hashes have no order.
    // The changelog is read only then: a release builds whatever it holds.
    let version = env::var("AGENT_RELAY_PROBE_VERSION")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            let changelog = repository.join("CHANGELOG.md");
            println!("cargo:rerun-if-changed={}", changelog.display());
            let text = fs::read_to_string(&changelog)
                .unwrap_or_else(|error| panic!("{}: {error}", changelog.display()));
            let base = text
                .lines()
                .filter_map(|line| line.strip_prefix("## v"))
                .map(str::trim)
                .find(|heading| !heading.is_empty())
                .unwrap_or_else(|| {
                    panic!(
                        "{} has no `## v<version>` release heading",
                        changelog.display()
                    )
                });
            build_version::development_version(base, &revision)
        });
    Identity { version, revision }
}
