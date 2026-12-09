//! Fontconfig process-private registration.
pub(super) fn load(path: &std::path::Path) -> Result<(), String> {
    use std::ffi::{c_int, c_void, CString};
    #[link(name = "fontconfig")]
    unsafe extern "C" {
        fn FcConfigAppFontAddFile(config: *mut c_void, file: *const u8) -> c_int;
    }
    let path = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: Fontconfig accepts null for the current process configuration;
    // path is NUL-terminated and kept alive throughout the call.
    (unsafe { FcConfigAppFontAddFile(std::ptr::null_mut(), path.as_ptr().cast()) } != 0)
        .then_some(())
        .ok_or_else(|| "Fontconfig refused the bundled font".into())
}
