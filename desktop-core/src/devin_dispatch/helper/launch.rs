//! Launch only the code identity validated before process creation. macOS
//! cannot execute an open file descriptor. Use its public Foundation launch
//! constraint only after the security-configuration eligibility check;
//! configuration eligibility is not a separate AMFI attestation.
use std::io;
#[cfg(target_os = "macos")]
use std::process::ExitStatus;
#[cfg(target_os = "macos")]
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
#[cfg(target_os = "macos")]
pub(in crate::devin_dispatch) mod enforcement;
#[cfg(target_os = "macos")]
mod image;
#[cfg(target_os = "macos")]
mod native;
#[cfg(target_os = "macos")]
mod token;
#[cfg(target_os = "macos")]
pub(super) use image::Image;

pub(in crate::devin_dispatch) fn available() -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        native::available()?;
        enforcement::check()
    }
    #[cfg(not(target_os = "macos"))]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Verified Devin launch is unavailable on this platform",
    ))
}

#[cfg(not(target_os = "macos"))]
pub(in crate::devin_dispatch) type Child = tokio::process::Child;
#[cfg(target_os = "macos")]
pub(in crate::devin_dispatch) struct Child {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    handle: Handle,
}
#[cfg(target_os = "macos")]
enum Handle {
    #[cfg(target_os = "macos")]
    Native(native::Process),
    #[cfg(test)]
    Fixture(tokio::process::Child),
}
#[cfg(target_os = "macos")]
impl Child {
    pub(in crate::devin_dispatch) fn id(&self) -> Option<u32> {
        match &self.handle {
            #[cfg(target_os = "macos")]
            Handle::Native(process) => process.id(),
            #[cfg(test)]
            Handle::Fixture(child) => child.id(),
        }
    }
    pub(in crate::devin_dispatch) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        match &mut self.handle {
            #[cfg(target_os = "macos")]
            Handle::Native(process) => Ok(process.try_wait()),
            #[cfg(test)]
            Handle::Fixture(child) => child.try_wait(),
        }
    }
    pub(in crate::devin_dispatch) async fn wait(&mut self) -> io::Result<ExitStatus> {
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
    pub(in crate::devin_dispatch) fn start_kill(&mut self) -> io::Result<()> {
        match &mut self.handle {
            #[cfg(target_os = "macos")]
            Handle::Native(process) => process.start_kill(),
            #[cfg(test)]
            Handle::Fixture(child) => child.start_kill(),
        }
    }
    pub(super) async fn kill(&mut self) -> io::Result<()> {
        self.start_kill()?;
        self.wait().await.map(|_| ())
    }
}
#[cfg(all(test, target_os = "macos"))]
impl From<tokio::process::Child> for Child {
    fn from(mut child: tokio::process::Child) -> Self {
        Self {
            stdin: child.stdin.take(),
            stdout: child.stdout.take(),
            stderr: child.stderr.take(),
            handle: Handle::Fixture(child),
        }
    }
}
#[cfg(all(test, target_os = "macos"))]
mod tests;
#[cfg(not(target_os = "macos"))]
pub(super) struct Image;
#[cfg(not(target_os = "macos"))]
impl Image {
    pub(super) fn prepare(_: &super::runtime::Runtime) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Verified Devin launch is unavailable on this platform",
        ))
    }
    pub(super) fn spawn(&self, _: &[&str]) -> io::Result<Child> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Verified Devin launch is unavailable on this platform",
        ))
    }
    pub(super) fn identity(&self) -> Option<&crate::executable_identity::ExecutableIdentity> {
        None
    }
    pub(super) fn requirement(&self) -> &str {
        "false"
    }
}
