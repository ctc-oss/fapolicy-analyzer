// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Trust database model shared by the store, the checker and the trust pages.
//!
//! GTK-free so it can be unit tested; the widgets live in `crate::pages::trust`.

pub mod apply;
pub mod changes;
pub mod checker;

use fapolicy_trust::stat::{Actual, Status};
use fapolicy_trust::Trust;

pub use checker::TrustChecker;

/// Which trust database an entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrustKind {
    /// fapolicyd's rpm-backed trust (read only here).
    System,
    /// fapolicyd.trust and trust.d, which the analyzer edits.
    Ancillary,
}

/// On-disk check result, the `T` / `D` / `U` tags of the Python UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrustStatus {
    /// File matches the trusted size and hash.
    Trusted,
    /// File exists but differs from the trust entry.
    Discrepancy,
    /// File is missing, or the check has not run.
    Unknown,
}

/// One checked trust entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustEntry {
    pub path: String,
    /// Size recorded in the trust database.
    pub size: u64,
    /// Hash recorded in the trust database.
    pub hash: String,
    pub status: TrustStatus,
    /// What is on disk now; `None` when the file is missing.
    pub actual: Option<Actual>,
}

impl TrustEntry {
    /// Seconds since the epoch the file was last modified, if it exists.
    pub fn last_modified(&self) -> Option<u64> {
        self.actual.as_ref().map(|a| a.last_modified)
    }
}

impl From<Status> for TrustEntry {
    fn from(status: Status) -> Self {
        let (trust, actual, status) = match status {
            Status::Trusted(t, a) => (t, Some(a), TrustStatus::Trusted),
            Status::Discrepancy(t, a) => (t, Some(a), TrustStatus::Discrepancy),
            Status::Missing(t) => (t, None, TrustStatus::Unknown),
        };
        let Trust { path, size, hash } = trust;
        TrustEntry {
            path,
            size,
            hash,
            status,
            actual,
        }
    }
}

/// Check one trust entry against the file system. I/O errors other than "not
/// found" are reported as unknown, as the Python binding did.
pub fn check(trust: &Trust) -> TrustEntry {
    fapolicy_trust::stat::check(trust)
        .unwrap_or_else(|e| {
            log::debug!("trust check failed for {}: {e:?}", trust.path);
            Status::Missing(trust.clone())
        })
        .into()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn trust(path: &str, size: u64, hash: &str) -> Trust {
        Trust::new(path, size, hash)
    }

    #[test]
    fn missing_file_is_unknown() {
        let entry = check(&trust("/definitely/not/here", 1, "abc"));
        assert_eq!(entry.status, TrustStatus::Unknown);
        assert_eq!(entry.last_modified(), None);
    }

    #[test]
    fn matching_file_is_trusted_and_changed_file_is_discrepancy() {
        let mut file = tempfile::NamedTempFile::new().expect("tempfile");
        file.write_all(b"hello").expect("write");
        let path = file.path().to_str().expect("utf-8 path").to_string();
        // sha256("hello")
        let hash = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

        let trusted = check(&trust(&path, 5, hash));
        assert_eq!(trusted.status, TrustStatus::Trusted);
        assert!(trusted.last_modified().is_some());

        // HEAD rejects a malformed digest before comparing the file.
        assert_eq!(check(&trust(&path, 5, "0000")).status, TrustStatus::Unknown);
        let changed = check(&trust(&path, 5, &"0".repeat(64)));
        assert_eq!(changed.status, TrustStatus::Discrepancy);
        assert_eq!(changed.actual.map(|a| a.hash), Some(hash.to_string()));
    }
}
