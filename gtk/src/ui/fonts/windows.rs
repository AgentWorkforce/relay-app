//! Windows process-private registration.

pub(super) fn load(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::Gdi::AddFontResourceExW;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: valid terminated path, FR_PRIVATE limits registration to this
    // process, and the reserved third argument is null.
    (unsafe { AddFontResourceExW(path.as_ptr(), 0x10, std::ptr::null()) } > 0)
        .then_some(())
        .ok_or_else(|| "Windows refused the bundled font".into())
}
