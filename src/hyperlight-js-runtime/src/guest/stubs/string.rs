/*
Copyright 2026 The Hyperlight Authors.

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
*/
use core::ffi::{c_char, c_int, c_void};
use core::ptr;

#[cfg_attr(hyperlight, unsafe(no_mangle))]
unsafe extern "C" fn memchr(src: *const c_void, byte: c_int, count: usize) -> *mut c_void {
    let src = src.cast::<u8>();
    for offset in 0..count {
        // SAFETY: The caller guarantees that count bytes are readable.
        let current = unsafe { src.add(offset) };
        if unsafe { current.read() } == byte as u8 {
            return current.cast_mut().cast();
        }
    }
    ptr::null_mut()
}

#[cfg_attr(hyperlight, unsafe(no_mangle))]
unsafe extern "C" fn strchr(src: *const c_char, byte: c_int) -> *mut c_char {
    let mut current = src.cast::<u8>();
    loop {
        // SAFETY: The caller guarantees a readable, NUL-terminated string.
        let value = unsafe { current.read() };
        if value == byte as u8 {
            return current.cast_mut().cast();
        }
        if value == 0 {
            return ptr::null_mut();
        }
        // SAFETY: A non-NUL byte precedes the end of the string allocation.
        current = unsafe { current.add(1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memchr_returns_first_matching_byte_including_nul() {
        let bytes = [7u8, 0, 255, 255, 9];
        let src = bytes.as_ptr();
        unsafe {
            assert_eq!(
                memchr(src.cast(), 0, bytes.len()),
                src.add(1).cast_mut().cast()
            );
            assert_eq!(
                memchr(src.cast(), 511, bytes.len()),
                src.add(2).cast_mut().cast()
            );
        }
    }

    #[test]
    fn memchr_respects_count_and_handles_empty_input() {
        let bytes = [7u8, 8, 9];
        unsafe {
            assert!(memchr(bytes.as_ptr().cast(), 9, 2).is_null());
            assert!(memchr(ptr::null(), 7, 0).is_null());
        }
    }

    #[test]
    fn strchr_returns_first_match_and_string_terminator() {
        let bytes = b"\xffa\xffa\0z";
        let src = bytes.as_ptr().cast::<c_char>();
        unsafe {
            assert_eq!(strchr(src, -1), src.cast_mut());
            assert_eq!(strchr(src, 97), src.add(1).cast_mut());
            assert_eq!(strchr(src, 0), src.add(4).cast_mut());
            assert!(strchr(src, 122).is_null());
        }
    }

    #[test]
    fn strchr_handles_empty_string() {
        let src = c"".as_ptr();
        unsafe {
            assert_eq!(strchr(src, 0), src.cast_mut());
            assert!(strchr(src, 97).is_null());
        }
    }
}
