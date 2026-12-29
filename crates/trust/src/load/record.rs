/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::{Published, Rec};
use crate::source::TrustSource;
use crate::Trust;
use std::sync::Arc;

fn read_key(key: &[u8]) -> (String, Option<&'static str>) {
    if let Some(hash) = key.strip_suffix(&[0]) {
        if hash.len() == 128 && hash.iter().all(u8::is_ascii_hexdigit) {
            return (
                String::from_utf8_lossy(hash).into_owned(),
                Some("Opaque SHA-512 key for an overlong path"),
            );
        }
    }
    match std::str::from_utf8(key) {
        Ok(path) if path.starts_with('/') && !path.chars().any(char::is_control) => {
            (path.to_owned(), None)
        }
        _ => (
            format!("key:{:x?}", key),
            Some("Invalid or non-UTF-8 LMDB path"),
        ),
    }
}

// The key is independent of the backend payload. In particular, a pathname
// may have leading/trailing spaces and older RPM values left-pad digests.
fn read_value(value: &[u8], id: &mut Option<u32>) -> Result<(u64, String), &'static str> {
    let mut fields = value
        .split(u8::is_ascii_whitespace)
        .filter(|s| !s.is_empty());
    let mut number = || {
        let digits = std::str::from_utf8(fields.next()?).ok()?;
        digits.bytes().all(|b| b.is_ascii_digit()).then_some(digits)
    };
    *id = Some(
        number()
            .and_then(|s| s.parse().ok())
            .ok_or("Invalid LMDB source ID")?,
    );
    let size = number()
        .and_then(|s| s.parse().ok())
        .ok_or("Invalid LMDB file size")?;
    let hash = fields
        .next()
        .filter(|s| s.iter().all(u8::is_ascii_hexdigit))
        .ok_or("Invalid LMDB digest")?;
    if fields.next().is_some() {
        return Err("Unexpected fields in LMDB value");
    }
    Ok((size, String::from_utf8_lossy(hash).into_owned()))
}

/// Preserve malformed pairs as diagnostic rows. The display strings are
/// never used for filesystem checks when a key or value cannot be decoded.
pub(super) fn decode(key: &[u8], value: &[u8]) -> Rec {
    let (path, key_error) = read_key(key);
    let mut id = None;
    let mut msg = key_error.map(str::to_owned);
    let (size, hash) = match read_value(value, &mut id) {
        Ok(pair) => pair,
        Err(reason) => {
            msg = Some(reason.to_owned());
            (0, String::new())
        }
    };
    if let Some(unknown @ 4..) = id {
        msg.get_or_insert_with(|| format!("Unsupported LMDB source ID {unknown}"));
    }
    let mut row = Rec::from_source(Trust { path, size, hash }, TrustSource::System);
    row.published = Some(Arc::new(Published {
        key: key.into(),
        value: value.into(),
        id,
        verifiable: msg.is_none(),
    }));
    row.msg = msg;
    row
}
