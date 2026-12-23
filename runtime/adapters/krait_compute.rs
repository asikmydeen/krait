// Link one generated compute library using rustc -l dylib=NAME.
use std::ffi::{c_char, c_void, CStr};

unsafe extern "C" {
    fn kr_output_bytes(n: u32) -> usize;
    fn kr_compute(
        input: *const u32,
        n: u32,
        output: *mut c_void,
        bytes: usize,
        error: *mut c_char,
        cap: usize,
    ) -> i32;
    fn kr_shutdown();
}

pub fn map_into(input: &[u32], output: &mut [u32]) -> Result<(), String> {
    let n = u32::try_from(input.len()).map_err(|_| "too many elements")?;
    let bytes = std::mem::size_of_val(input);
    // The slices keep disjoint, aligned storage alive through the synchronous call.
    unsafe {
        if output.len() < input.len() || kr_output_bytes(1) != 4 || kr_output_bytes(n) != bytes {
            return Err("invalid map capacity or operation".into());
        }
        let mut error = [0 as c_char; 1024];
        if kr_compute(
            input.as_ptr(),
            n,
            output.as_mut_ptr().cast(),
            bytes,
            error.as_mut_ptr(),
            error.len(),
        ) != 0
        {
            error[1023] = 0;
            let msg = CStr::from_ptr(error.as_ptr()).to_string_lossy();
            return Err(if msg.is_empty() {
                "compute failed".into()
            } else {
                msg.into_owned()
            });
        }
    }
    Ok(())
}

/// # Safety
/// No other call into the library may overlap shutdown.
pub unsafe fn shutdown() {
    unsafe { kr_shutdown() }
}
