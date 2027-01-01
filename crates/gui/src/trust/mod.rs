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

use std::path::Path;

use fapolicy_trust::db::Rec;
use fapolicy_trust::source::TrustSource;
use fapolicy_trust::stat::{Actual, Status};
#[cfg(test)]
use fapolicy_trust::Trust;

pub use checker::TrustChecker;

/// Which trust database an entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrustKind {
    /// All published records in fapolicyd's LMDB snapshot (read only).
    System,
    /// fapolicyd.trust and trust.d, which the analyzer edits.
    Ancillary,
}

/// The checker distinguishes missing files, failed reads and unverifiable records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrustStatus {
    /// File matches the trusted size and hash.
    Trusted,
    /// File exists but differs from the trust entry.
    Discrepancy,
    Missing,
    Error,
    Unknown,
}

/// Keep the entire checked row. A published key can have multiple backend
/// values, even when the displayed name, size and digest are identical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustEntry {
    pub record: Rec,
    pub status: TrustStatus,
    /// Editable source relative to trust.d, or "" for the primary file.
    /// Published rows never have a destination.
    pub destination: Option<String>,
}

impl TrustEntry {
    pub(crate) fn checked(record: &Rec, directory: &Path) -> Self {
        let record = record.clone().checked();
        let status = match &record.status {
            Some(Status::Trusted(..)) => TrustStatus::Trusted,
            Some(Status::Discrepancy(..)) => TrustStatus::Discrepancy,
            Some(Status::Missing(_)) => TrustStatus::Missing,
            None if !record.is_verifiable() => TrustStatus::Unknown,
            None if record.msg.is_some() => TrustStatus::Error,
            None => TrustStatus::Unknown,
        };
        let destination = match &record.source {
            Some(TrustSource::Ancillary) => Some(String::new()),
            Some(TrustSource::DFile(path)) => Path::new(path)
                .strip_prefix(directory)
                .ok()
                .and_then(Path::to_str)
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            _ => None,
        };
        Self {
            record,
            status,
            destination,
        }
    }

    pub fn path(&self) -> &str {
        &self.record.trusted.path
    }

    /// Only match the backend candidate this observation came from.
    pub fn matches(&self, rec: &Rec) -> bool {
        self.record.source == rec.source
            && self.record.trusted == rec.trusted
            && self.record.raw_entry() == rec.raw_entry()
    }

    pub fn source_label(&self) -> String {
        let source = self.record.origin();
        match self.record.source_id() {
            Some(id) => format!("{source} ({id})"),
            None => source.to_owned(),
        }
    }

    pub fn actual(&self) -> Option<&Actual> {
        match &self.record.status {
            Some(Status::Trusted(_, actual) | Status::Discrepancy(_, actual)) => Some(actual),
            _ => None,
        }
    }

    pub fn has_check(&self) -> bool {
        self.record.is_verifiable() && self.record.algorithm().is_some() && self.actual().is_some()
    }

    pub fn last_modified(&self) -> Option<u64> {
        self.actual().map(|a| a.last_modified)
    }
}

#[cfg(test)]
fn check(trust: &Trust) -> TrustEntry {
    TrustEntry::checked(
        &Rec::from_source(trust.clone(), TrustSource::Ancillary),
        Path::new(""),
    )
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
        let entry = check(&trust("/definitely/not/here", 1, &"a".repeat(64)));
        assert_eq!(entry.status, TrustStatus::Missing);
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
        assert_eq!(changed.actual().map(|a| a.hash.as_str()), Some(hash));
    }

    #[test]
    fn unreadable_is_not_missing_and_invalid_is_not_a_discrepancy() {
        let directory = tempfile::tempdir().expect("directory");
        let path = directory.path().to_str().expect("UTF-8");
        let failed = check(&trust(path, 0, &"0".repeat(64)));
        assert_eq!(failed.status, TrustStatus::Error);
        assert!(failed.record.diagnostic().is_some());
        assert!(!failed.has_check());
        let invalid = check(&trust(path, 0, "0000"));
        assert_eq!(invalid.status, TrustStatus::Unknown);
        assert!(invalid.record.diagnostic().is_some());
        assert!(!invalid.record.is_verifiable());
    }

    #[test]
    fn equal_paths_keep_their_own_source_and_digest() {
        let directory = tempfile::tempdir().expect("directory");
        let path = directory.path().join("file");
        std::fs::write(&path, b"").expect("fixture");
        let file = path.to_str().expect("UTF-8");
        let fragment = directory.path().join("site.trust");
        let primary = Rec::from_source(
            trust(
                file,
                0,
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            TrustSource::Ancillary,
        );
        let secondary = Rec::from_source(
            trust(file, 0, &"a".repeat(64)),
            TrustSource::DFile(fragment.display().to_string()),
        );
        let p = TrustEntry::checked(&primary, directory.path());
        let f = TrustEntry::checked(&secondary, directory.path());
        assert_eq!(p.path(), f.path());
        assert_eq!(p.destination.as_deref(), Some(""));
        assert_eq!(f.destination.as_deref(), Some("site.trust"));
        assert_eq!(p.status, TrustStatus::Trusted);
        assert_eq!(f.status, TrustStatus::Discrepancy);
        assert!(p.has_check() && f.has_check());
    }
}
