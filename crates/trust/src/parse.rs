/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::error::Error;
use crate::error::Error::MalformattedTrustEntry;
use crate::Trust;

/// Parse a trust record from a string
/// Formatted as three space separated values
/// PATH SIZE HASH
/// The hash value may contain additional leading whitespace, for sha1 for example
pub fn trust_record(s: &str) -> Result<Trust, Error> {
    if let Some((i, hash)) = s.trim().rsplit_once(' ') {
        if let Some((f, sz)) = i.trim().rsplit_once(' ') {
            let size = sz
                .parse()
                .map_err(|e| MalformattedTrustEntry(format!("size parse {e} [{s}]")))?;
            Ok(Trust {
                path: f.to_owned(),
                size,
                hash: hash.to_owned(),
            })
        } else {
            Err(MalformattedTrustEntry(format!("path parse [{s}]")))
        }
    } else {
        Err(MalformattedTrustEntry(format!("hash parse [{s}]")))
    }
}
