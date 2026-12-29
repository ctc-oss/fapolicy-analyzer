/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::time::UNIX_EPOCH;

use fapolicy_util::sha;

use crate::error::Error;
use crate::error::Error::{FileIoError, MetaError};
use crate::Trust;

#[cfg(test)]
mod tests;

/// Actual delivers metadata about the current file that exists on the filesystem.
/// This is used to identify discrepancies between the trusted and the actual files.
#[derive(PartialEq, Eq, Clone, Debug)]
pub struct Actual {
    pub size: u64,
    pub hash: String,
    pub last_modified: u64,
}

/// Trust status tag
#[derive(PartialEq, Eq, Clone, Debug)]
pub enum Status {
    /// Filesystem matches trust
    Trusted(Trust, Actual),
    /// Filesystem does not match trust
    Discrepancy(Trust, Actual),
    /// Does not exist on filesystem
    Missing(Trust),
}

/// fapolicyd identifies package digests by their hexadecimal width.
/// The file backend always stores SHA-256.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl Algorithm {
    pub(crate) fn identify(hash: &str, file_backend: bool) -> Result<Self, &'static str> {
        if !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid hexadecimal digest");
        }
        if file_backend && hash.len() != 64 {
            return Err("File trust requires a 64-character SHA-256 digest");
        }
        match hash.len() {
            32 => Ok(Self::Md5),
            40 => Ok(Self::Sha1),
            64 => Ok(Self::Sha256),
            128 => Ok(Self::Sha512),
            _ => Err("Unsupported digest length"),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha512 => "SHA-512",
        }
    }

    pub(crate) fn verify(self, t: &Trust) -> Result<Status, Error> {
        check_with(t, |src| match self {
            Self::Md5 => sha::md5_digest(src),
            Self::Sha1 => sha::sha1_digest(src),
            Self::Sha256 => sha::sha256_digest(src),
            Self::Sha512 => sha::sha512_digest(src),
        })
    }
}

/// Check a standalone trust value. Use Rec::checked for sourced records.
pub fn check(t: &Trust) -> Result<Status, Error> {
    Algorithm::identify(&t.hash, false)
        .map_err(|msg| Error::MalformattedTrustEntry(msg.into()))?
        .verify(t)
}

fn check_with(
    t: &Trust,
    digest: impl FnOnce(&mut dyn Read) -> Result<String, sha::Error>,
) -> Result<Status, Error> {
    let path = Path::new(&t.path);
    let file = match crate::read::open_regular(path, true) {
        Ok(f) => f,
        // A dangling symlink has an entry of its own. Never offer to
        // clean it up as if the directory entry itself were absent.
        Err(e)
            if e.kind() == ErrorKind::NotFound
                && path
                    .symlink_metadata()
                    .is_err_and(|err| err.kind() == ErrorKind::NotFound) =>
        {
            return Ok(Status::Missing(t.clone()))
        }
        Err(e) => return Err(FileIoError(e)),
    };
    let meta = file.metadata()?;
    let mut src = (&file).take(meta.len().saturating_add(1));
    let hash = digest(&mut src)?;
    ensure_unchanged(&t.path, &meta, &file)?;
    if src.limit() != 1 {
        return Err(MetaError("File size changed during verification".into()));
    }
    let actual = Actual {
        size: meta.len(),
        hash,
        last_modified: meta
            .modified()
            .map_err(|e| MetaError(format!("{e}")))?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| MetaError("failed to convert to epoch seconds".into()))?
            .as_secs(),
    };
    if actual.size == t.size && actual.hash.eq_ignore_ascii_case(&t.hash) {
        Ok(Status::Trusted(t.clone(), actual))
    } else {
        Ok(Status::Discrepancy(t.clone(), actual))
    }
}

/// Reject a moving target, including a path that was replaced during a read.
pub(crate) fn ensure_unchanged(
    path: &str,
    before: &std::fs::Metadata,
    file: &File,
) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let id = |m: &std::fs::Metadata| {
        (
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    };
    if id(before) != id(&file.metadata()?) || id(before) != id(&std::fs::metadata(path)?) {
        return Err(std::io::Error::other(format!(
            "File changed while reading {path}"
        )));
    }
    Ok(())
}
