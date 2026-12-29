/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! A successful write acknowledges submission only. The daemon can reject
//! the operation without sending a response to this FIFO.

use crate::error::Error;
use crate::fapolicyd::FIFO_PIPE;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

const UPDATE_FIFO: &str = "fapolicyd-update.fifo";

#[repr(u8)]
enum Command {
    ReloadTrust = b'1',
    FlushCache = b'2',
    ReloadRules = b'3',
}

/// Submit a rule reload request.
pub fn reload_rules() -> Result<(), Error> {
    Command::ReloadRules.send(Path::new(FIFO_PIPE))
}

/// Submit a cache flush request.
pub fn flush_cache() -> Result<(), Error> {
    Command::FlushCache.send(Path::new(FIFO_PIPE))
}

/// Submit a trust database reload request.
pub fn reload_trust() -> Result<(), Error> {
    Command::ReloadTrust.send(Path::new(FIFO_PIPE))
}

impl Command {
    fn send(self, legacy: &Path) -> Result<(), Error> {
        // The RPM plugin changes the FIFO name. Only fall back when the
        // preferred endpoint is absent, including during daemon upgrades.
        let primary = legacy.with_file_name(UPDATE_FIFO);
        let (path, meta) = match fs::symlink_metadata(&primary) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (legacy, fs::symlink_metadata(legacy)),
            result => (primary.as_path(), result),
        };
        let submit = || {
            let expected = meta?;
            check_fifo(&expected)?;
            let mut fifo = OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_NOCTTY)
                .open(path)?;
            let actual = fifo.metadata()?;
            check_fifo(&actual)?;
            if expected.dev() != actual.dev() || expected.ino() != actual.ino() {
                return Err(io::Error::other("FIFO changed during open"));
            }
            self.write_request(&mut fifo)
        };
        submit().map_err(|err| Error::FapolicydReloadFail(format!("{}: {err}", path.display())))
    }

    fn write_request(self, writer: &mut impl Write) -> io::Result<()> {
        // One nonblocking write below PIPE_BUF is atomic. A missing reader
        // or full pipe fails immediately. Never send a partial record again.
        match writer.write(&[self as u8, b'\n'])? {
            2 => Ok(()),
            n => Err(io::Error::other(format!(
                "short FIFO write ({n} of 2 bytes)"
            ))),
        }
    }
}

fn check_fifo(meta: &fs::Metadata) -> io::Result<()> {
    if !meta.file_type().is_fifo() || meta.mode() & 0o7777 != 0o660 {
        return Err(io::Error::other("expected an update FIFO with mode 0660"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::fs::{File, Permissions};
    use std::io::Read;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use tempfile::tempdir;

    fn reader(path: &Path) -> File {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: name is a valid NUL-terminated pathname for this call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o660) }, 0);
        fs::set_permissions(path, Permissions::from_mode(0o660)).unwrap();
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .unwrap()
    }

    fn received(f: &mut File) -> Vec<u8> {
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn sends_exactly_one_request_with_native_precedence() {
        let tmp = tempdir().unwrap();
        let legacy = tmp.path().join("fapolicyd.fifo");
        assert!(Command::ReloadRules.send(&legacy).is_err());
        let mut old = reader(&legacy);
        Command::ReloadTrust.send(&legacy).unwrap();
        assert_eq!(received(&mut old), b"1\n");
        let mut primary = reader(&tmp.path().join(UPDATE_FIFO));
        Command::FlushCache.send(&legacy).unwrap();
        assert_eq!(received(&mut primary), b"2\n");
        assert!(received(&mut old).is_empty());
        fs::remove_file(&legacy).unwrap();
        Command::ReloadRules.send(&legacy).unwrap();
        assert_eq!(received(&mut primary), b"3\n");
    }

    #[test]
    fn rejects_wrong_type_symlink_permissions_and_no_reader_without_fallback() {
        let tmp = tempdir().unwrap();
        let legacy = tmp.path().join("fapolicyd.fifo");
        let primary = tmp.path().join(UPDATE_FIFO);
        let mut old = reader(&legacy);
        let send = || Command::ReloadRules.send(&legacy);
        fs::write(&primary, "unchanged").unwrap();
        assert!(send().is_err());
        assert_eq!(fs::read(&primary).unwrap(), b"unchanged");
        fs::remove_file(&primary).unwrap();
        symlink(&legacy, &primary).unwrap();
        assert!(send().is_err());
        fs::remove_file(&primary).unwrap();
        let mut current = reader(&primary);
        for mode in [0, 0o600, 0o666, 0o1660] {
            fs::set_permissions(&primary, Permissions::from_mode(mode)).unwrap();
            assert!(send().is_err());
        }
        assert!(received(&mut current).is_empty());
        fs::set_permissions(&primary, Permissions::from_mode(0o660)).unwrap();
        drop(current);
        assert!(send().is_err());
        assert!(received(&mut old).is_empty());
    }

    #[test]
    fn short_write_is_an_error() {
        let mut output = [0u8; 1];
        let result = Command::ReloadRules.write_request(&mut &mut output[..]);
        assert!(result.unwrap_err().to_string().contains("short FIFO write"));
        assert_eq!(output, [b'3']);
    }

    #[test]
    fn a_full_pipe_fails_without_waiting() {
        let tmp = tempdir().unwrap();
        let legacy = tmp.path().join("fapolicyd.fifo");
        let _reader = reader(&legacy);
        let mut writer = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&legacy)
            .unwrap();
        let error = loop {
            if let Err(e) = writer.write_all(&[0u8; 4096]) {
                break e;
            }
        };
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(Command::ReloadTrust.send(&legacy).is_err());
    }
}
