//! Small, synchronous UTF-8 C API. Each call returns owned JSON.
use super::*;
use std::ffi::{CStr, CString, c_char};
unsafe fn text(p: *const c_char) -> Result<String> {
    if p.is_null() {
        return Err("missing argument".into());
    }
    // SAFETY: see opt_run's input contract. Never retain borrowed pointers.
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .map(String::from)
        .map_err(|_| "expected UTF-8".into())
}
/// # Safety
/// All non-null pointers must reference readable NUL-terminated strings through
/// return. Release the result once with opt_free in the same library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opt_run(
    command: *const c_char,
    src: *const c_char,
    dst: *const c_char,
) -> *mut c_char {
    let result = std::panic::catch_unwind(|| -> Result<Value> {
        // SAFETY: guaranteed for non-null pointers by the caller.
        let cmd = unsafe { text(command) }?;
        let input = unsafe { text(src) }?;
        match cmd.as_str() {
            "info" => info(input),
            "verify" => verify(input),
            "encode" => encode(input, unsafe { text(dst) }?),
            "decode" => decode(input, unsafe { text(dst) }?),
            _ => Err("unknown operation".into()),
        }
    });
    let v = match result {
        Ok(Ok(v)) => json!({"ok":true,"value":v}),
        Ok(Err(e)) => json!({"ok":false,"error":e}),
        Err(_) => json!({"ok":false,"error":"internal error"}),
    };
    CString::new(v.to_string())
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
/// # Safety
/// Accepts null, or an unmodified live pointer returned by opt_run exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn opt_free(p: *mut c_char) {
    if !p.is_null() {
        // SAFETY: ownership is returned to the originating allocator.
        drop(unsafe { CString::from_raw(p) })
    }
}
