/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use crate::error::Error;
use crate::source::TrustSource;
use crate::stat::{check, Actual, Status};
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
    pub(crate) lookup: HashMap<String, Rec>,
}

impl From<HashMap<String, Rec>> for DB {
    fn from(lookup: HashMap<String, Rec>) -> Self {
        Self {
            lookup,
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
        self.lookup.iter()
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
        self.active.len() + self.lookup.len()
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty() && self.lookup.is_empty()
    }

    /// For single-result callers, prefer the published record. Use active_for
    /// when every candidate is required.
    pub fn get(&self, k: &str) -> Option<&Rec> {
        self.active_for(k).first().or_else(|| self.lookup.get(k))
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
            self.lookup
                .get_mut(&checked.trusted.path)
                .filter(|r| r.source == checked.source && r.trusted == checked.trusted)
        };
        if let Some(row) = row {
            row.status = checked.status;
            row.msg = checked.msg;
        }
    }

    /// Put a record into the lookup table using the path of the trusted file
    /// This method takes only a record to ensure the key to value mapping is enforced.
    pub fn put(&mut self, v: Rec) -> Option<Rec> {
        self.lookup.insert(v.trusted.path.clone(), v)
    }

    /// Only editable source rows may be modified.
    pub fn get_mut(&mut self, k: &str) -> Option<&mut Rec> {
        self.lookup.get_mut(k)
    }

    /// Filter editable rows without dropping published records.
    pub fn filter<F>(&mut self, f: F) -> Vec<Rec>
    where
        F: Fn(&Rec) -> bool,
    {
        // https://github.com/rust-lang/rust/issues/59618
        //self.lookup.drain_filter(f).collect()
        let mut ks = vec![];
        let mut rem = vec![];
        for (k, rec) in self.lookup.iter() {
            if !f(rec) {
                ks.push(k.clone())
            }
        }
        for k in ks {
            if let Some(r) = self.lookup.remove(&k) {
                rem.push(r);
            }
        }
        rem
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
    pub(crate) published: Option<Arc<Published>>,
}

impl Rec {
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

    pub fn is_verifiable(&self) -> bool {
        self.published.as_ref().is_none_or(|entry| entry.verifiable)
    }

    /// Preserve every row when checking an inventory, including failed reads.
    pub fn checked(mut self) -> Self {
        if self.is_verifiable() {
            self.status = None;
            self.msg = None;
            match check(&self.trusted) {
                Ok(status) => self.status = Some(status),
                Err(error) => self.msg = Some(error.to_string()),
            }
        }
        self
    }

    /// Check a Rec into a Rec with updated status
    pub fn status_check(rec: Rec) -> Result<Rec, Error> {
        if !rec.is_verifiable() {
            return Ok(rec);
        }
        let status = check(&rec.trusted)?;
        Ok(Rec {
            status: Some(status),
            ..rec
        })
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
