/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::{from_lmdb, Error, DB};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

/// Refresh only the published rows. A service restart can finish before the
/// new database is visible. Return false if we read a snapshot but could not
/// confirm the file changes, e.g. when the file backend is disabled.
pub fn refresh_published(path: &Path, target: &mut DB, previous: &DB) -> Result<bool, Error> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut delay = Duration::from_millis(100);
    refresh(
        target,
        previous,
        || from_lmdb(path),
        || {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            std::thread::sleep(delay.min(remaining));
            delay = (delay * 2).min(Duration::from_millis(800));
            true
        },
    )
}

fn files(db: &DB) -> BTreeSet<(&str, u64, String)> {
    db.editable()
        .map(|(path, row)| {
            (
                path.as_str(),
                row.trusted.size,
                row.trusted.hash.to_ascii_lowercase(),
            )
        })
        .collect()
}

fn refresh(
    target: &mut DB,
    previous: &DB,
    mut read: impl FnMut() -> Result<DB, Error>,
    mut retry: impl FnMut() -> bool,
) -> Result<bool, Error> {
    // LMDB coalesces identical values from multiple trust fragments. An
    // unrelated RPM or Debian entry for the same path must never confirm an edit.
    let before = files(previous);
    let after = files(target);
    let matches = |db: &DB| -> Result<bool, Error> {
        for item @ (path, size, hash) in before.symmetric_difference(&after) {
            let mut rows = db.active_for(path);
            if rows.is_empty() {
                // As in lookup(), an overlong key is the SHA-512 of its path.
                rows = db.active_for(&fapolicy_util::sha::sha512_digest(path.as_bytes())?);
            }
            let present = rows.iter().any(|r| {
                r.source_id() == Some(2)
                    && r.trusted.size == *size
                    && r.trusted.hash.eq_ignore_ascii_case(hash)
            });
            if present != after.contains(item) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    loop {
        // Drop every LMDB transaction before waiting or reopening a new slot.
        match read() {
            Ok(snapshot) => {
                let confirmed = matches(&snapshot)?;
                if confirmed || !retry() {
                    target.active = snapshot.active;
                    return Ok(confirmed);
                }
            }
            Err(error) => {
                if !retry() {
                    return Err(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Rec;
    use crate::load::record;
    use crate::source::TrustSource;
    use crate::Trust;

    fn draft() -> DB {
        let mut db = DB::new();
        for name in ["one", "two"] {
            db.put_source(Rec::from_source(
                Trust::new("/file", 12, "abcd"),
                TrustSource::DFile(name.into()),
            ));
        }
        db
    }

    fn publication(values: &[&[u8]]) -> DB {
        DB::from_active(values.iter().map(|v| record::decode(b"/file", v)).collect())
    }

    #[test]
    fn retry_until_the_file_record_matches_and_keep_all_origins() {
        let mut target = draft();
        let mut reads = [
            Err(Error::LmdbNotFound("replaced".into())),
            Ok(publication(&[b"1 12 abcd", b"2 12 0000"])),
            Ok(publication(&[b"1 12 abcd", b"2 12 abcd", b"3 12 abcd"])),
        ]
        .into_iter();
        assert!(refresh(&mut target, &DB::new(), || reads.next().unwrap(), || true).unwrap());
        assert_eq!(target.active().len(), 3);
        assert_eq!(target.editable_for("/file").len(), 2);
        let old = target.clone();
        target.remove_source("/file", &TrustSource::DFile("one".into()));
        assert!(refresh(
            &mut target,
            &old,
            || Ok(publication(&[b"2 12 abcd"])),
            || false
        )
        .unwrap());
        target.remove_source("/file", &TrustSource::DFile("two".into()));
        let mut reads = [publication(&[b"2 12 abcd"]), publication(&[b"1 12 abcd"])].into_iter();
        assert!(refresh(&mut target, &old, || Ok(reads.next().unwrap()), || true).unwrap());
        assert_eq!(target.active()[0].source_id(), Some(1));
        assert!(target.editable_for("/file").is_empty());
        assert_eq!(old.active().len(), 3);
    }

    #[test]
    fn timeout_returns_real_rows_and_read_failure_preserves_the_last_snapshot() {
        let mut target = draft();
        let mut retries = 0;
        assert!(!refresh(
            &mut target,
            &DB::new(),
            || Ok(publication(&[b"1 12 abcd"])),
            || {
                retries += 1;
                retries < 3
            }
        )
        .unwrap());
        assert_eq!(retries, 3);
        assert_eq!(target.active()[0].source_id(), Some(1));
        assert!(refresh(
            &mut target,
            &DB::new(),
            || Err(Error::LmdbPermissionDenied("test".into())),
            || false
        )
        .is_err());
        assert_eq!(target.active()[0].source_id(), Some(1));
        assert_eq!(target.editable_for("/file").len(), 2);
    }
}
