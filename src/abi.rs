#![allow(dead_code)]

use std::ffi::c_void;

pub const VERSION: u32 = 1;
pub const OK: i32 = 0;
pub const ERROR: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub ptr: *const u8,
    pub len: usize,
}

impl Bytes {
    pub fn from_str(value: &str) -> Self {
        Self { ptr: value.as_ptr(), len: value.len() }
    }

    pub unsafe fn as_slice<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            &[]
        } else {
            // SAFETY: the caller guarantees pointer validity and length.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }

    pub unsafe fn as_str<'a>(self) -> Result<&'a str, std::str::Utf8Error> {
        std::str::from_utf8(unsafe { self.as_slice() })
    }
}

pub type Output = unsafe extern "C" fn(*mut c_void, Bytes);
pub type AbiVersion = unsafe extern "C" fn() -> u32;
pub type Create = unsafe extern "C" fn(Bytes, Output, *mut c_void) -> *mut c_void;
pub type Translate =
    unsafe extern "C" fn(*const c_void, Bytes, Bytes, Bytes, Output, *mut c_void) -> i32;
pub type Destroy = unsafe extern "C" fn(*mut c_void);
