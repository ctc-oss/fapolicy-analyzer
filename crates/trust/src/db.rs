/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use crate::error::Error;
use crate::read::TrustFile;
use crate::source::TrustSource;
use crate::stat::{Actual, Algorithm, Status};
use crate::{parse, Trust};

#[derive(Clone, Debug)]
pub enum DbEntry {
    Valid(Trust),
    WithWarning(Trust, String),
    Invalid { text: String, error: String },
    Comment(String),
}

/// Published records and editable sources have independent lifetimes. A
/// changeset never replaces a record in the snapshot read from LMDB.
#[derive(Clone, Debug, Default)]
pub struct DB {
    pub(crate) active: Arc<Vec<Rec>>,
    lookup: HashMap<String, Vec<Rec>>,
    pub(crate) sources: Arc<BTreeMap<PathBuf, TrustFile>>,
    pub(crate) source_errors: Vec<String>,
    pub(crate) removed: Vec<(TrustSource, String)>,
}

impl From<HashMap<String, Rec>> for DB {
    fn from(lookup: HashMap<String, Rec>) -> Self {
        Self {
            lookup: lookup
                .into_iter()
                .map(|(key, rec)| (key, vec![rec]))
                .collect(),
            ..Self::default()
        }
    }
}

impl DB {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn from_active(mut active: Vec<Rec>) -> Self {
        // Invalid keys have escaped display names. Sort by those names as
        // well, keeping the daemon's duplicate order for identical keys.
        active.sort_by(|a, b| a.trusted.path.cmp(&b.trusted.path));
        Self {
            active: Arc::new(active),
            ..Self::default()
        }
    }

    /// Every key/value pair in the published database, including diagnostics.
    pub fn active(&self) -> &[Rec] {
        &self.active
    }

    /// All published candidates for one path, or an opaque key as displayed.
    pub fn active_for(&self, key: &str) -> &[Rec] {
        let start = self
            .active
            .partition_point(|r| r.trusted.path.as_str() < key);
        let tail = &self.active[start..];
        &tail[..tail.partition_point(|r| r.trusted.path == key)]
    }

    pub fn editable(&self) -> impl Iterator<Item = (&String, &Rec)> {
        self.lookup
            .iter()
            .flat_map(|(path, rows)| rows.iter().map(move |r| (path, r)))
    }

    pub fn editable_for(&self, path: &str) -> &[Rec] {
        self.lookup.get(path).map(Vec::as_slice).unwrap_or_default()
    }

    pub(crate) fn editable_mut(&mut self) -> impl Iterator<Item = &mut Rec> {
        self.lookup.values_mut().flatten()
    }

    /// Physical inputs at load time, including empty files and duplicate rows.
    pub fn source_files(&self) -> &BTreeMap<PathBuf, TrustFile> {
        &self.sources
    }

    pub fn source_errors(&self) -> &[String] {
        &self.source_errors
    }

    pub fn ensure_complete(&self) -> io::Result<()> {
        if let Some(error) = self.source_errors.first() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Incomplete trust sources. Reload before editing. {error}"),
            ));
        }
        Ok(())
    }

    /// Combined view. A path may occur multiple times, even within one backend.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Rec)> {
        self.active
            .iter()
            .map(|r| (&r.trusted.path, r))
            .chain(self.editable())
    }

    pub fn values(&self) -> Vec<&Rec> {
        self.iter().map(|(_, r)| r).collect()
    }

    pub fn len(&self) -> usize {
        self.active.len() + self.lookup.values().map(Vec::len).sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty() && self.lookup.is_empty()
    }

    /// For single-result callers, prefer the published record. Use active_for
    /// when every candidate is required.
    pub fn get(&self, k: &str) -> Option<&Rec> {
        self.active_for(k)
            .first()
            .or_else(|| self.editable_for(k).first())
    }

    /// Apply disk observations only to the row they came from. In particular,
    /// late callbacks for replaced drafts must not overwrite a newer result.
    pub fn merge_status(&mut self, checked: Rec) {
        let row = if checked.published.is_some() {
            let key = &checked.trusted.path;
            let start = self.active.partition_point(|r| r.trusted.path < *key);
            Arc::make_mut(&mut self.active)[start..]
                .iter_mut()
                .take_while(|r| r.trusted.path == *key)
                .find(|r| r.published == checked.published)
        } else {
            self.lookup.get_mut(&checked.trusted.path).and_then(|rows| {
                rows.iter_mut()
                    .find(|r| r.source == checked.source && r.trusted == checked.trusted)
            })
        };
        if let Some(row) = row {
            row.status = checked.status;
            row.msg = checked.msg;
            row.unavailable = checked.unavailable;
        }
    }

    /// Legacy path replacement. Source-aware editors use put_source instead.
    pub fn put(&mut self, v: Rec) -> Option<Rec> {
        self.lookup
            .insert(v.trusted.path.clone(), vec![v])
            .and_then(|rows| rows.into_iter().next())
    }

    /// The first occurrence of a path in each file is effective. Two
    /// different fragments can legitimately contain that same path.
    pub fn put_source(&mut self, v: Rec) -> Option<Rec> {
        let rows = self.lookup.entry(v.trusted.path.clone()).or_default();
        let origin = v.source.as_ref().unwrap_or(&TrustSource::Ancillary);
        if let Some(row) = rows.iter_mut().find(|r| r.in_source(origin)) {
            return Some(std::mem::replace(row, v));
        }
        rows.push(v);
        None
    }

    pub fn get_source(&self, path: &str, origin: &TrustSource) -> Option<&Rec> {
        self.editable_for(path).iter().find(|r| r.in_source(origin))
    }

    pub fn remove_source(&mut self, path: &str, origin: &TrustSource) -> Option<Rec> {
        let rows = self.lookup.get_mut(path)?;
        let index = rows.iter().position(|r| r.in_source(origin))?;
        let prior = rows.remove(index);
        let deleted = (origin.clone(), path.to_owned());
        if !self.removed.contains(&deleted) {
            self.removed.push(deleted);
        }
        if rows.is_empty() {
            self.lookup.remove(path);
        }
        Some(prior)
    }

    /// Only editable source rows may be modified.
    pub fn get_mut(&mut self, k: &str) -> Option<&mut Rec> {
        self.lookup.get_mut(k)?.first_mut()
    }

    /// Filter editable rows without dropping published records.
    pub fn filter<F>(&mut self, f: F) -> Vec<Rec>
    where
        F: Fn(&Rec) -> bool,
    {
        let mut removed = Vec::new();
        self.lookup.retain(|_, rows| {
            rows.retain(|rec| {
                if f(rec) {
                    true
                } else {
                    removed.push(rec.clone());
                    false
                }
            });
            !rows.is_empty()
        });
        removed
    }
}

/// Raw identity survives a display conversion and distinguishes duplicate
/// values even when the parsed size, digest and origin happen to agree.
#[derive(PartialEq, Eq, Clone, Debug)]
pub(crate) struct Published {
    pub key: Box<[u8]>,
    pub value: Box<[u8]>,
    pub id: Option<u32>,
    pub verifiable: bool,
}

/// Trust Record
/// Provides the trusted state and optionally the source of the trust and the actual state
#[derive(PartialEq, Eq, Clone, Debug)]
pub struct Rec {
    pub trusted: Trust,
    pub status: Option<Status>,
    actual: Option<Actual>,
    pub source: Option<TrustSource>,
    pub msg: Option<String>,
    unavailable: bool,
    pub(crate) published: Option<Arc<Published>>,
}

impl Rec {
    fn in_source(&self, source: &TrustSource) -> bool {
        self.source.as_ref().unwrap_or(&TrustSource::Ancillary) == source
    }

    /// Create a sourced record
    pub fn from_source(t: Trust, s: TrustSource) -> Self {
        Rec {
            source: Some(s),
            ..Rec::without_source(t)
        }
    }

    pub fn without_source(t: Trust) -> Self {
        Rec {
            trusted: t,
            status: None,
            actual: None,
            source: None,
            msg: None,
            unavailable: false,
            published: None,
        }
    }

    /// Is this record from system trust
    pub fn is_system(&self) -> bool {
        matches!(&self.source, Some(TrustSource::System))
    }

    /// Is this record from ancillary trust
    pub fn is_ancillary(&self) -> bool {
        matches!(
            &self.source,
            Some(TrustSource::Ancillary | TrustSource::DFile(_))
        )
    }

    /// The daemon's backend ID, including zero and future IDs.
    pub fn source_id(&self) -> Option<u32> {
        self.published.as_ref()?.id
    }

    pub fn origin(&self) -> &str {
        match &self.source {
            Some(TrustSource::Ancillary) => "Primary",
            Some(TrustSource::DFile(path)) => path,
            _ => match self.source_id() {
                Some(1) => "RPM",
                Some(2) => "File",
                Some(3) => "Debian",
                Some(0) | None => "Unknown",
                Some(_) => "Unsupported",
            },
        }
    }

    pub fn raw_entry(&self) -> Option<(&[u8], &[u8])> {
        let entry = self.published.as_ref()?;
        Some((&entry.key, &entry.value))
    }

    fn digest_algorithm(&self) -> Result<Algorithm, &'static str> {
        Algorithm::identify(
            &self.trusted.hash,
            self.is_ancillary() || self.source_id() == Some(2),
        )
    }

    /// The recorded digest algorithm, independent of provider availability.
    pub fn algorithm(&self) -> Option<&'static str> {
        self.digest_algorithm().ok().map(Algorithm::name)
    }

    /// Include unsupported widths even before the background check starts.
    pub fn diagnostic(&self) -> Option<&str> {
        self.msg
            .as_deref()
            .or_else(|| self.digest_algorithm().err())
    }

    pub fn is_verifiable(&self) -> bool {
        !self.unavailable
            && self.published.as_ref().is_none_or(|entry| entry.verifiable)
            && self.digest_algorithm().is_ok()
    }

    /// Preserve every row when checking an inventory, including failed reads.
    pub fn checked(mut self) -> Self {
        if let Err(error) = self.check_disk() {
            self.msg = Some(error.to_string());
        }
        self
    }

    fn check_disk(&mut self) -> Result<(), Error> {
        if self
            .published
            .as_ref()
            .is_some_and(|entry| !entry.verifiable)
        {
            return Ok(());
        }
        self.status = None;
        self.unavailable = false;
        let algorithm = match self.digest_algorithm() {
            Ok(algorithm) => algorithm,
            Err(reason) => {
                self.msg = Some(reason.to_owned());
                return Ok(());
            }
        };
        self.msg = None;
        match algorithm.verify(&self.trusted) {
            Ok(status) => self.status = Some(status),
            Err(Error::HashError(e @ fapolicy_util::sha::Error::Unavailable(_))) => {
                self.unavailable = true;
                self.msg = Some(e.to_string());
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// Propagate failed filesystem operations to callers staging an edit.
    pub fn status_check(mut rec: Rec) -> Result<Rec, Error> {
        rec.check_disk()?;
        Ok(rec)
    }
}

impl FromStr for Rec {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Rec::without_source(parse::trust_record(s)?))
    }
}

#[cfg(test)]
mod tests {
    use std::iter::FromIterator;

    use crate::source::TrustSource::{Ancillary, DFile, System};

    use super::*;

    #[test]
    fn db_create() {
        assert!(DB::default().is_empty());
        assert!(DB::new().is_empty());
        assert!(DB::from(HashMap::new()).is_empty());

        let t1: Trust = Trust::new("/foo", 1, "0x00");
        let source = HashMap::from_iter(vec![(t1.path.clone(), Rec::without_source(t1.clone()))]);
        let db: DB = source.into();
        assert!(!db.is_empty());
        assert!(matches!(db.get(&t1.path), Some(n) if n.trusted == t1))
    }

    #[test]
    fn db_crud() {
        let mut db = DB::new();
        let t1: Trust = Trust::new("/foo", 1, "0x00");
        let t1b: Trust = Trust::new("/foo", 2, "0x01");
        let t2: Trust = Trust::new("/bar", 3, "0x02");

        assert_eq!(db.len(), 0);
        assert!(db.is_empty());

        // inserting trust uses its path
        assert!(db.put(Rec::without_source(t1.clone())).is_none());
        assert_eq!(*db.iter().next().unwrap().0, t1.path);
        assert_eq!(db.len(), 1);
        assert!(!db.is_empty());

        // trust entries are discrimiated by path
        assert!(db.put(Rec::without_source(t2.clone())).is_none());
        assert_eq!(db.get(&t2.path).unwrap().trusted.path, t2.path);
        assert_eq!(db.len(), 2);

        // overwriting trust with same path will return existing and replace it
        assert!(matches!(db.put(Rec::without_source(t1b.clone())), Some(n) if n.trusted == t1));
        assert_eq!(db.get(&t1b.path).unwrap().trusted.path, t1b.path);
        assert_eq!(db.len(), 2);
        assert!(!db.is_empty());
    }

    #[test]
    fn rec_create() {
        let t: Trust = Trust::new("/foo", 1, "0x00");

        let rec = Rec::without_source(t.clone());
        assert_eq!(rec.trusted, t);
        assert!(rec.actual.is_none());
        assert!(rec.source.is_none());

        let rec = Rec::from_source(t.clone(), System);
        assert_eq!(*rec.source.as_ref().unwrap(), System);
        assert!(rec.is_system());
        assert!(!rec.is_ancillary());

        let rec = Rec::from_source(t, TrustSource::Ancillary);
        assert_eq!(*rec.source.as_ref().unwrap(), TrustSource::Ancillary);
        assert!(!rec.is_system());
        assert!(rec.is_ancillary());
    }

    #[test]
    fn rec_source() {
        let t: Trust = Trust::new("/foo", 1, "0x00");

        assert!(!Rec::without_source(t.clone()).is_ancillary());
        assert!(!Rec::without_source(t.clone()).is_system());

        assert!(Rec::from_source(t.clone(), DFile("foo".to_string())).is_ancillary());
        assert!(Rec::from_source(t.clone(), Ancillary).is_ancillary());
        assert!(Rec::from_source(t, System).is_system());
    }
}
