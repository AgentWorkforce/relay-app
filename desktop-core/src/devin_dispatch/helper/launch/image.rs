use super::{enforcement, native, Child};
use crate::{devin_dispatch::runtime, executable_identity::ExecutableIdentity};
use core_foundation::{
    base::{CFType, TCFType},
    data::CFData,
    dictionary::{CFDictionary, CFDictionaryRef},
    string::{CFString, CFStringRef},
};
use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
use std::{
    fs::{File, Metadata, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub(in crate::devin_dispatch::helper) struct Image {
    path: PathBuf,
    identity: ExecutableIdentity,
    requirement: String,
    hash: Vec<u8>,
    _file: File,
    _code: SecStaticCode,
}
impl Image {
    pub(in crate::devin_dispatch::helper) fn prepare(
        runtime: &runtime::Runtime,
    ) -> io::Result<Self> {
        super::available()?;
        if !runtime.signed() {
            return Err(refused());
        }
        Self::capture(&runtime.executable, runtime::CLI_REQUIREMENT)
    }
    pub(super) fn capture(path: &Path, requirement: &str) -> io::Result<Self> {
        native::available()?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let held = file.metadata()?;
        if !held.is_file() {
            return Err(refused());
        }
        // Darwin fdesc stat reports the fdesc mount device, so /dev/fd/N
        // cannot substitute for the executable's real fstat/path identity.
        let identity = ExecutableIdentity::of(path).ok_or_else(refused)?;
        if !unchanged(&file, path, &held) {
            return Err(refused());
        }
        let url = core_foundation::url::CFURL::from_path(path, false).ok_or_else(refused)?;
        let code = SecStaticCode::from_path(&url, Flags::NONE).map_err(|_| refused())?;
        let vendor = requirement
            .parse::<SecRequirement>()
            .map_err(|_| refused())?;
        code.check_validity(Flags::STRICT_VALIDATE, &vendor)
            .map_err(|_| refused())?;
        // The SAME validated static object retains its CodeDirectory. Never
        // recapture a path object or convert a running SecCode to static code.
        let hash = validated_hash(&code).ok_or_else(refused)?;
        if ExecutableIdentity::of(path).as_ref() != Some(&identity)
            || !unchanged(&file, path, &held)
        {
            return Err(refused());
        }
        let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(Self {
            path: path.into(),
            identity,
            requirement: format!("({requirement}) and cdhash H\"{hex}\""),
            hash,
            _file: file,
            _code: code,
        })
    }
    pub(in crate::devin_dispatch::helper) fn identity(&self) -> Option<&ExecutableIdentity> {
        Some(&self.identity)
    }
    pub(in crate::devin_dispatch::helper) fn requirement(&self) -> &str {
        &self.requirement
    }
    pub(in crate::devin_dispatch::helper) fn spawn(&self, arguments: &[&str]) -> io::Result<Child> {
        enforcement::admit(|| native::spawn(&self.path, arguments, &self.hash))
    }
}
fn unchanged(file: &File, path: &Path, held: &Metadata) -> bool {
    let expected = (held.dev(), held.ino(), held.len(), held.modified().ok());
    [file.metadata(), std::fs::metadata(path)]
        .into_iter()
        .all(|metadata| {
            metadata.is_ok_and(|m| (m.dev(), m.ino(), m.len(), m.modified().ok()) == expected)
        })
}
fn refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "The prelaunch Devin image could not be verified",
    )
}
fn validated_hash(code: &SecStaticCode) -> Option<Vec<u8>> {
    unsafe extern "C" {
        static kSecCodeInfoUnique: CFStringRef;
        fn SecCodeCopySigningInformation(
            code: security_framework_sys::code_signing::SecStaticCodeRef,
            flags: u32,
            info: *mut CFDictionaryRef,
        ) -> i32;
    }
    let mut info = std::ptr::null();
    // SAFETY: code is a retained, successfully validated SecStaticCode. The
    // public API returns a +1 dictionary on success; its exported key is an
    // immortal CFString. Both CF wrappers follow their documented rules.
    unsafe {
        if SecCodeCopySigningInformation(code.as_concrete_TypeRef(), 0, &mut info) != 0
            || info.is_null()
        {
            return None;
        }
        let info = CFDictionary::<CFString, CFType>::wrap_under_create_rule(info);
        let key = CFString::wrap_under_get_rule(kSecCodeInfoUnique);
        let hash = info.find(&key)?.downcast::<CFData>()?.bytes().to_vec();
        (hash.len() == 20).then_some(hash)
    }
}
