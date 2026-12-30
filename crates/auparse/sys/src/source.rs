/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::cursor::Cursor;
use crate::error::Error;
use crate::error::Error::NativeInitFail;
use crate::{auparse_init, ausource_t_AUSOURCE_FILE, ausource_t_AUSOURCE_LOGS, with_auparse};
use std::ffi::CString;
use std::path::Path;
use std::ptr;
use std::ptr::NonNull;

pub fn logs() -> Result<Cursor, Error> {
    let au = with_auparse(|| unsafe { auparse_init(ausource_t_AUSOURCE_LOGS, ptr::null()) });
    match NonNull::new(au) {
        Some(au) => Ok(Cursor::new(au)),
        None => Err(NativeInitFail),
    }
}

pub fn file(path: &Path) -> Result<Cursor, Error> {
    let path = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| NativeInitFail)?;
    let au =
        with_auparse(|| unsafe { auparse_init(ausource_t_AUSOURCE_FILE, path.as_ptr().cast()) });
    match NonNull::new(au) {
        Some(au) => Ok(Cursor::new(au)),
        None => Err(NativeInitFail),
    }
}
