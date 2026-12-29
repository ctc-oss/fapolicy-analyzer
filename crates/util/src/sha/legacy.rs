/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Check historical package digests through the configured OpenSSL 3
//! providers. Never enable a provider or relax the system crypto policy.
use super::Error;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::io::{self, Read, Write};
use std::ptr::{null, null_mut};

// Link the runtime soname so building requires no development symlink.
#[link(name = "libcrypto.so.3", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn EVP_MD_fetch(lib: *mut c_void, name: *const c_char, props: *const c_char) -> *mut c_void;
    fn EVP_MD_free(md: *mut c_void);
    fn EVP_MD_get_size(md: *const c_void) -> c_int;
    fn EVP_MD_CTX_new() -> *mut c_void;
    fn EVP_MD_CTX_free(ctx: *mut c_void);
    fn EVP_DigestInit_ex2(ctx: *mut c_void, md: *const c_void, params: *const c_void) -> c_int;
    fn EVP_DigestUpdate(ctx: *mut c_void, buf: *const c_void, len: usize) -> c_int;
    fn EVP_DigestFinal_ex(ctx: *mut c_void, out: *mut u8, len: *mut c_uint) -> c_int;
}

struct Context {
    md: *mut c_void,
    ctx: *mut c_void,
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: Each handle belongs to this context. The free functions
        // accept null handles, including those from partial initialization.
        unsafe {
            EVP_MD_CTX_free(self.ctx);
            EVP_MD_free(self.md);
        }
    }
}

impl Write for Context {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // SAFETY: io::copy receives an initialized context. The buffer is
        // borrowed for this call only and its byte length matches the slice.
        if unsafe { EVP_DigestUpdate(self.ctx, buf.as_ptr().cast(), buf.len()) } != 1 {
            return Err(io::Error::other("OpenSSL digest update failed"));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn digest(mut src: impl Read, name: &CStr, size: usize) -> Result<String, Error> {
    // EVP_MAX_MD_SIZE
    let mut bytes = [0u8; 64];
    // SAFETY: name is NUL-terminated. Null options use the process defaults.
    // Check both handles before use and check the output width before finalizing.
    let mut state = unsafe {
        let state = Context {
            md: EVP_MD_fetch(null_mut(), name.as_ptr(), null()),
            ctx: EVP_MD_CTX_new(),
        };
        if state.ctx.is_null() {
            return Err(io::Error::other("OpenSSL digest context allocation failed").into());
        }
        if state.md.is_null()
            || size > bytes.len()
            || EVP_MD_get_size(state.md) != size as c_int
            || EVP_DigestInit_ex2(state.ctx, state.md, null()) != 1
        {
            return Err(Error::Unavailable(name.to_string_lossy().into_owned()));
        }
        state
    };
    io::copy(&mut src, &mut state)?;
    let mut len = 0;
    // SAFETY: The initialized context has the checked fixed digest size,
    // and both output pointers remain valid for the duration of the call.
    if unsafe { EVP_DigestFinal_ex(state.ctx, bytes.as_mut_ptr(), &mut len) } != 1
        || len as usize != size
    {
        return Err(io::Error::other("OpenSSL digest finalization failed").into());
    }
    Ok(bytes[..size].iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_provider_is_reported_without_a_fallback() {
        let error = digest(io::empty(), c"no-such-digest", 16).unwrap_err();
        assert!(matches!(error, Error::Unavailable(_)));
    }
}
