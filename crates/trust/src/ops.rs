/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_util::sha::sha256_digest;
use std::collections::HashMap;
use std::io;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::db::{Rec, DB};
use crate::error::Error;
use crate::ops::TrustOp::{Add, Del, Ins};
use crate::source::TrustSource;
use crate::stat::{Actual, Status};
use crate::Trust;

#[derive(Clone, Debug)]
pub enum TrustOp {
    Add(String),
    Del(String),
    Ins(String, u64, String),
}

fn origin(
    db: &DB,
    path: &str,
    choice: Option<&str>,
    directory: &Path,
) -> Result<TrustSource, Error> {
    if let Some(name) = choice {
        if name.is_empty() {
            return Ok(TrustSource::Ancillary);
        }
        let dest = crate::write::fragment(db, directory, name)?;
        return Ok(TrustSource::DFile(dest.to_string_lossy().into_owned()));
    }
    // Legacy changesets have only a path. Never guess between two files.
    match db.editable_for(path) {
        [] => {
            let mut old = db.removed.iter().filter(|(_, p)| p == path);
            let first = old.next().map(|(source, _)| source.clone());
            if old.next().is_some() {
                return Err(io::Error::other("Select the trust source to restore").into());
            }
            Ok(first.unwrap_or(TrustSource::Ancillary))
        }
        [record] => Ok(record.source.clone().unwrap_or(TrustSource::Ancillary)),
        _ => {
            Err(io::Error::other(format!("Multiple trust sources for {path}. Select one.")).into())
        }
    }
}

impl TrustOp {
    fn run(&self, trust: &mut DB, choice: Option<&str>, directory: &Path) -> Result<(), Error> {
        let path = match self {
            Add(p) | Del(p) | Ins(p, ..) => p,
        };
        let source = origin(trust, path, choice, directory)?;
        let t = match self {
            Add(path) => {
                // The observed metadata belongs to the same descriptor as the digest.
                let (t, actual) = new_trust_record(path)?;
                let mut rec = Rec::from_source(t.clone(), source);
                rec.status = Some(Status::Trusted(t, actual));
                trust.put_source(rec);
                return Ok(());
            }
            Ins(path, size, hash) => Trust::new(path, *size, hash),
            Del(path) => {
                trust.remove_source(path, &source);
                return Ok(());
            }
        };
        trust.put_source(Rec::status_check(Rec::from_source(t, source))?);
        Ok(())
    }
}

fn to_pair(trust_op: &TrustOp) -> (String, String) {
    match trust_op {
        Add(path) => (path.to_string(), "Add".to_string()),
        Del(path) => (path.to_string(), "Del".to_string()),
        Ins(path, _size, _hash) => (path.to_string(), "Ins".to_string()),
    }
}

pub enum ChangesetErr {
    NotFound,
}

/// mutable append-only container for change operations
#[derive(Default, Clone, Debug)]
pub struct Changeset {
    changes: Vec<(TrustOp, Option<String>)>,
}

impl Changeset {
    pub fn new() -> Self {
        Changeset { changes: vec![] }
    }

    pub fn apply(&self, trust: DB) -> DB {
        self.try_apply(trust)
            .expect("failed to apply trust changes")
    }

    /// Discard the draft if an input disappears or cannot be read.
    pub fn try_apply(&self, trust: DB) -> Result<DB, Error> {
        self.try_apply_in(trust, Path::new(""))
    }

    pub fn try_apply_in(&self, mut trust: DB, directory: &Path) -> Result<DB, Error> {
        if !self.is_empty() {
            trust.ensure_complete()?;
        }
        for (change, choice) in &self.changes {
            change.run(&mut trust, choice.as_deref(), directory)?;
        }
        Ok(trust)
    }

    pub fn add(&mut self, path: &str) {
        self.changes.push((Add(path.to_string()), None))
    }

    pub fn del(&mut self, path: &str) {
        self.changes.push((Del(path.to_string()), None))
    }

    /// An empty destination selects the primary file. Fragments are relative to trust.d.
    pub fn add_to(&mut self, path: &str, destination: &str) {
        self.changes
            .push((Add(path.into()), Some(destination.into())))
    }

    pub fn del_from(&mut self, path: &str, destination: &str) {
        self.changes
            .push((Del(path.into()), Some(destination.into())))
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

pub fn get_path_action_map(cs: &Changeset) -> HashMap<String, String> {
    cs.changes.iter().map(|(op, _)| to_pair(op)).collect()
}

fn new_trust_record(path: &str) -> Result<(Trust, Actual), Error> {
    if !Path::new(path).is_absolute() || path.contains(['\r', '\n', '\0']) {
        return Err(io::Error::other("Expected an absolute trust path on one line").into());
    }
    let f = crate::read::open_regular(Path::new(path), true)?;
    let before = f.metadata()?;
    let mut src = BufReader::new(&f).take(before.len().saturating_add(1));
    let sha = sha256_digest(&mut src)?;
    if src.limit() != 1 {
        return Err(Error::MetaError("File size changed during hashing".into()));
    }

    crate::stat::ensure_unchanged(path, &before, &f)?;
    let last_modified = before
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| Error::MetaError(e.to_string()))?
        .as_secs();
    Ok((
        Trust::new(path, before.len(), &sha),
        Actual {
            size: before.len(),
            hash: sha,
            last_modified,
        },
    ))
}

pub trait InsChange {
    fn ins(&mut self, path: &str, size: u64, hash: &str);
}

impl InsChange for Changeset {
    fn ins(&mut self, path: &str, size: u64, hash: &str) {
        self.changes
            .push((Ins(path.to_string(), size, hash.to_string()), None))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn make_trust(path: &str, size: u64, hash: &str) -> Trust {
        Trust {
            path: path.to_string(),
            size,
            hash: hash.to_string(),
        }
    }

    fn make_default_trust_at(path: &str) -> Trust {
        Trust {
            path: path.to_string(),
            ..make_default_trust()
        }
    }

    fn make_default_trust() -> Trust {
        make_trust(
            "/home/user/my_ls",
            157984,
            "61a9960bf7d255a85811f4afcac51067b8f2e4c75e21cf4f2af95319d4ed1b87",
        )
    }

    #[test]
    fn changeset_simple() {
        let expected = make_default_trust();

        let mut xs = Changeset::new();
        xs.ins(&expected.path, expected.size, &expected.hash);
        assert_eq!(xs.len(), 1);

        let store = xs.apply(DB::default());
        assert_eq!(store.len(), 1);

        let actual = store.get(&expected.path).unwrap();
        assert_eq!(actual.trusted, expected);
    }

    #[test]
    fn changeset_multiple_changes() {
        let mut xs = Changeset::new();
        xs.ins("/foo/bar", 1000, "12345");
        xs.ins("/foo/fad", 1000, "12345");
        assert_eq!(xs.len(), 2);

        let store = xs.apply(DB::default());
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn changeset_del_existing() {
        let mut source = HashMap::new();
        source.insert(
            "/foo/bar".to_string(),
            Rec::without_source(make_default_trust_at("/foo/bar")),
        );

        let existing = DB::from(source);
        assert_eq!(existing.len(), 1);

        let mut xs = Changeset::new();
        xs.del("/foo/bar");
        assert_eq!(xs.len(), 1);

        let existing = xs.apply(existing);
        assert_eq!(existing.len(), 0);
    }

    #[test]
    fn changeset_add_then_del() {
        let mut xs = Changeset::new();
        xs.ins("/foo/bar", 1000, "12345");
        assert_eq!(xs.len(), 1);

        xs.del("/foo/bar");
        assert_eq!(xs.len(), 2);

        let store = xs.apply(DB::default());
        assert_eq!(store.len(), 0);
    }

    #[test]
    fn changeset_multiple_changes_same_file() {
        let expected = make_default_trust();

        let mut xs = Changeset::new();
        xs.ins(&expected.path, 1000, "12345");
        assert_eq!(xs.len(), 1);
        xs.ins(&expected.path, expected.size, &expected.hash);

        let store = xs.apply(DB::default());
        assert_eq!(store.len(), 1);

        let actual = store.get(&expected.path).unwrap();
        assert_eq!(actual.trusted, expected);
    }
}
