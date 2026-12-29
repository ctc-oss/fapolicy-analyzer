/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

mod file;
pub use file::{TrustFile, TrustFormat, TrustLine};

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use fapolicy_util::rpm::ensure_rpm_exists;
use fapolicy_util::rpm::Error::{ReadRpmDumpFailed, RpmDumpFailed};

use crate::error::Error;
use crate::source::TrustSourceEntry;
use crate::{parse, Trust};

fn context(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

/// Refuse special files before opening. A replacement during open must
/// neither block on a FIFO nor change which file we inspected.
pub fn open_regular(path: &Path, follow_links: bool) -> io::Result<File> {
    let expected = if follow_links {
        path.metadata()?
    } else {
        path.symlink_metadata()?
    };
    if !expected.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    let flags = libc::O_NONBLOCK | if follow_links { 0 } else { libc::O_NOFOLLOW };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)?;
    let actual = file.metadata()?;
    if !actual.is_file() || actual.ino() != expected.ino() || actual.dev() != expected.dev() {
        return Err(io::Error::other("file changed during open"));
    }
    Ok(file)
}

impl TrustFile {
    pub fn read(path: &Path, follow_links: bool) -> io::Result<Self> {
        let mut bytes = Vec::new();
        open_regular(path, follow_links)
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .and_then(|_| Self::parse(&bytes))
            .map_err(|e| context(path, e))
    }
}

/// A missing configured source is optional. A broken link, a missing
/// discovered entry or a failed traversal makes the inventory incomplete.
pub(crate) fn present(path: &Path) -> io::Result<bool> {
    // A trailing slash would follow even a dangling directory link.
    match path.components().as_path().symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(context(path, e)),
    }
}

/// fapolicyd 2.0.3+ reserves only the exact mkstemp basename.
pub fn is_reserved(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.as_encoded_bytes().strip_prefix(b".fapolicyd-tmp-"))
        .is_some_and(|suffix| suffix.len() == 6 && suffix.iter().all(u8::is_ascii_alphanumeric))
}

pub fn read_sorted_d_files(from: &Path) -> io::Result<Vec<PathBuf>> {
    read_sorted_d_files_for(from, true)
}

pub fn read_sorted_d_files_for(from: &Path, skip_temporary: bool) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![from.to_owned()];
    while let Some(dir) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| context(&dir, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| context(&dir, e))?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| context(&path, e))?;
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_symlink() {
                // The daemon walks physically, even for a dangling symlink.
                continue;
            } else if !kind.is_file() {
                return Err(context(
                    &path,
                    io::Error::other("not a regular trust fragment"),
                ));
            } else if !skip_temporary || !is_reserved(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Strict import for scratch databases. Parse every file before writing a row.
pub fn records(from: &Path) -> io::Result<Vec<(PathBuf, Trust)>> {
    if from.is_dir() {
        directory_records(from)
    } else {
        file_records(from, true)
    }
}

fn file_records(from: &Path, follow_links: bool) -> io::Result<Vec<(PathBuf, Trust)>> {
    let file = TrustFile::read(from, follow_links)?;
    Ok(file
        .records()
        .map(|record| (from.to_owned(), record.clone()))
        .collect())
}

fn directory_records(from: &Path) -> io::Result<Vec<(PathBuf, Trust)>> {
    let mut entries = Vec::new();
    for path in read_sorted_d_files(from)? {
        entries.extend(file_records(&path, false)?);
    }
    Ok(entries)
}

fn strings(entries: Vec<(PathBuf, Trust)>) -> Vec<TrustSourceEntry> {
    entries
        .into_iter()
        .map(|(origin, record)| (origin, record.to_string()))
        .collect()
}

pub fn from_file(from: &Path) -> io::Result<Vec<TrustSourceEntry>> {
    file_records(from, true).map(strings)
}

pub fn from_dir(from: &Path) -> io::Result<Vec<TrustSourceEntry>> {
    directory_records(from).map(strings)
}

/// directly load the rpm database
/// used to analyze the fapolicyd trust db for out of sync issues
pub fn rpm_trust(rpmdb: &Path) -> Result<Vec<Trust>, Error> {
    ensure_rpm_exists()?;

    let args = vec!["-qa", "--dump", "--dbpath", rpmdb.to_str().unwrap()];
    let res = Command::new("rpm")
        .args(args)
        .output()
        .map_err(RpmDumpFailed)?;

    match String::from_utf8(res.stdout) {
        Ok(data) => Ok(parse::rpm_db_entry(&data)),
        Err(_) => Err(ReadRpmDumpFailed.into()),
    }
}

#[cfg(test)]
mod tests {
    use crate::parse;

    #[test]
    fn parse_record() {
        let s =
            "/home/user/my-ls 157984 61a9960bf7d255a85811f4afcac51067b8f2e4c75e21cf4f2af95319d4ed1b87";
        let e = parse::trust_record(s).unwrap();
        assert_eq!(e.path, "/home/user/my-ls");
        assert_eq!(e.size, 157984);
        assert_eq!(
            e.hash,
            "61a9960bf7d255a85811f4afcac51067b8f2e4c75e21cf4f2af95319d4ed1b87"
        );
    }

    #[test]
    fn parse_record_with_space() {
        let s =
            "/home/user/my ls 157984 61a9960bf7d255a85811f4afcac51067b8f2e4c75e21cf4f2af95319d4ed1b87";
        let e = parse::trust_record(s).unwrap();
        assert_eq!(e.path, "/home/user/my ls");
        assert_eq!(e.size, 157984);
        assert_eq!(
            e.hash,
            "61a9960bf7d255a85811f4afcac51067b8f2e4c75e21cf4f2af95319d4ed1b87"
        );
    }
}
