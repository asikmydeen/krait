//! A tiny Rust library that Krait can call through the C ABI.
//!
//! Build it with `cargo build --release` inside this directory; it produces
//! `target/release/libkrait_rustlib.a`.

use std::ffi::CStr;
use std::os::raw::c_char;

/// Add two 64-bit integers.
#[no_mangle]
pub extern "C" fn krait_rust_add(a: i64, b: i64) -> i64 {
    a + b
}

/// Length of a NUL-terminated C string (as passed by Krait's `CStr`).
#[no_mangle]
pub extern "C" fn krait_rust_len(s: *const c_char) -> i64 {
    if s.is_null() {
        return -1;
    }
    let c = unsafe { CStr::from_ptr(s) };
    c.to_bytes().len() as i64
}

/// A static NUL-terminated greeting, read by Krait with `ptr_read_str`.
#[no_mangle]
pub extern "C" fn krait_rust_greeting() -> *const c_char {
    b"hello from rust\0".as_ptr() as *const c_char
}
