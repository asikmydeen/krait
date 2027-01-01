//! A tiny Rust library that Saanru can call through the C ABI.
//!
//! Build it with `cargo build --release` inside this directory; it produces
//! `target/release/libsaanru_rustlib.a`.

use std::ffi::CStr;
use std::os::raw::c_char;

/// Add two 64-bit integers.
#[no_mangle]
pub extern "C" fn saanru_rust_add(a: i64, b: i64) -> i64 {
    a + b
}

/// Length of a NUL-terminated C string (as passed by Saanru's `CStr`).
#[no_mangle]
pub extern "C" fn saanru_rust_len(s: *const c_char) -> i64 {
    if s.is_null() {
        return -1;
    }
    let c = unsafe { CStr::from_ptr(s) };
    c.to_bytes().len() as i64
}

/// A static NUL-terminated greeting, read by Saanru with `ptr_read_str`.
#[no_mangle]
pub extern "C" fn saanru_rust_greeting() -> *const c_char {
    b"hello from rust\0".as_ptr() as *const c_char
}

/// All 64 bits of a `uint64_t`, as a result and in a struct.
#[no_mangle]
pub extern "C" fn saanru_rust_top() -> u64 {
    u64::MAX
}

#[repr(C)]
pub struct Ids {
    pub small: u8,
    pub id: u64,
}

#[no_mangle]
pub extern "C" fn saanru_rust_flip(ids: &mut Ids) {
    ids.id = !ids.id;
}
