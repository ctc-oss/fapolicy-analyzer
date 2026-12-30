/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::{Rec, DB};
use crate::error::Error;
use crate::read::{self, TrustFile};
use crate::source::TrustSource;
use std::path::Path;
use std::sync::Arc;

use lmdb::{Cursor, Database, Environment, EnvironmentFlags, RoTransaction, Transaction};

use crate::error::Error::{LmdbFailure, LmdbNotFound, LmdbPermissionDenied};

mod publication;
mod record;
mod refresh;
pub use publication::Publication;
pub use refresh::refresh_published;
#[cfg(test)]
mod tests;

const META_DB: &str = "trust.meta";
const LEGACY_DB: &str = "trust.db";

/// Load a Trust DB
/// System entries are sourced from lmdb
/// File entries are sourced from trust.d and fapolicyd.trust
pub fn trust_db(lmdb: &Path, trust_d: &Path, trust_file: Option<&Path>) -> Result<DB, Error> {
    let db = trust_db_for(lmdb, trust_d, trust_file, true)?;
    db.ensure_complete()?;
    Ok(db)
}

/// Keep the active snapshot usable for diagnostics if an editable source
/// is unreadable. Every editor must check DB::ensure_complete before changes.
pub fn trust_db_for(
    lmdb: &Path,
    trust_d: &Path,
    trust_file: Option<&Path>,
    skip_temporary: bool,
) -> Result<DB, Error> {
    let mut db = from_lmdb(lmdb)?;
    if let Some(path) = trust_file {
        match read::present(path) {
            Ok(true) => add_source(&mut db, path, TrustSource::Ancillary),
            Ok(false) => (),
            Err(e) => db.source_errors.push(e.to_string()),
        }
    }
    let fragments = read::present(trust_d).and_then(|present| {
        if present {
            read::read_sorted_d_files_for(trust_d, skip_temporary)
        } else {
            Ok(Vec::new())
        }
    });
    match fragments {
        Ok(paths) => {
            for path in paths {
                if let Some(name) = path.to_str() {
                    add_source(&mut db, &path, TrustSource::DFile(name.to_owned()));
                } else {
                    db.source_errors
                        .push(format!("Non-UTF-8 trust fragment name {path:?}"));
                }
            }
        }
        Err(e) => db.source_errors.push(e.to_string()),
    }
    Ok(db)
}

fn add_source(db: &mut DB, path: &Path, origin: TrustSource) {
    let file = match TrustFile::read(path, origin == TrustSource::Ancillary) {
        Ok(file) => file,
        Err(e) => {
            db.source_errors.push(e.to_string());
            return;
        }
    };
    for record in file.records() {
        db.put_source(Rec::from_source(record.clone(), origin.clone()));
    }
    Arc::make_mut(&mut db.sources).insert(path.to_owned(), file);
}

/// Read the currently published trust records within one LMDB snapshot.
/// The database handle is valid only inside `read`. Copy out anything needed
/// for disk checks so the daemon can reclaim old pages after this returns.
pub fn with_active_db<T>(
    path: &Path,
    read: impl FnOnce(&RoTransaction<'_>, Database, Option<&Publication>) -> Result<T, Error>,
) -> Result<T, Error> {
    // Reopen on each refresh in case fapolicyd replaced its environment.
    // As in fapolicyd-cli, keep reader locking enabled and use the daemon's
    // mode in case a read-only open needs to recreate lock.mdb.
    let env = Environment::new()
        .set_max_dbs(128)
        .set_flags(EnvironmentFlags::READ_ONLY)
        .open_with_permissions(path, 0o660)
        .map_err(|e| match e {
            lmdb::Error::Other(2) => LmdbNotFound(path.display().to_string()),
            lmdb::Error::Other(13) => LmdbPermissionDenied(path.display().to_string()),
            e => LmdbFailure(e),
        })?;
    let tx = env.begin_ro_txn()?;
    let (db, publication) = active_db(&tx)?;
    read(&tx, db, publication.as_ref())
}

fn active_db(tx: &RoTransaction<'_>) -> Result<(Database, Option<Publication>), Error> {
    // SAFETY: with_active_db owns a private environment. Only this transaction
    // opens database handles in it, and they are used within that transaction.
    let current = unsafe { tx.open_db(Some(META_DB)) }.and_then(|meta| tx.get(meta, b"current"));
    let publication = match current {
        Ok(bytes) => Some(
            Publication::parse(bytes)
                .map_err(|msg| Error::MetaError(format!("{META_DB}/current: {msg}")))?,
        ),
        Err(lmdb::Error::NotFound) => None,
        Err(e) => return Err(e.into()),
    };
    let name = publication.as_ref().map_or(LEGACY_DB, |p| p.name.as_str());
    // SAFETY: same single transaction as above. A missing target is an error.
    let db = unsafe { tx.open_db(Some(name)) }.map_err(|e| match e {
        lmdb::Error::NotFound => Error::MetaError(format!("trust database {name} is missing")),
        e => LmdbFailure(e),
    })?;
    Ok((db, publication))
}

/// Load the active fapolicyd database, without an overlay from trust files.
pub fn from_lmdb(path: &Path) -> Result<DB, Error> {
    with_active_db(path, |tx, db, _| {
        let mut cursor = tx.open_ro_cursor(db)?;
        Ok(DB::from_active(
            cursor.iter().map(|(k, v)| record::decode(k, v)).collect(),
        ))
    })
}

/// Look up every backend value for one active key, under one read transaction.
/// An overlong path is indexed by its NUL-terminated hexadecimal SHA-512.
pub fn lookup(path: &Path, key: &[u8]) -> Result<Vec<Rec>, Error> {
    with_active_db(path, |tx, db, _| {
        let mut cursor = tx.open_ro_cursor(db)?;
        let mut find = |key: &[u8]| match cursor.iter_dup_of(&key) {
            Ok(rows) => Ok(rows.map(|(k, v)| record::decode(k, v)).collect()),
            Err(lmdb::Error::NotFound) => Ok(Vec::new()),
            Err(e) => Err(e),
        };
        // LMDB implementations can return NotFound or BadValSize for
        // overlong lookups. Try the exact key before its hashed form.
        match find(key) {
            Ok(rows) if rows.is_empty() => {}
            Err(lmdb::Error::BadValSize) if key.starts_with(b"/") => {}
            result => return Ok(result?),
        }
        let mut digest = if key.starts_with(b"/") {
            fapolicy_util::sha::sha512_digest(key)?.into_bytes()
        } else if key.len() == 128 && key.iter().all(u8::is_ascii_hexdigit) {
            key.to_vec()
        } else {
            return Ok(Vec::new());
        };
        digest.push(0);
        Ok(find(&digest)?)
    })
}

const USR_SHARE_ALLOWED_EXTS: [&str; 15] = [
    "pyc", "pyo", "py", "rb", "pl", "stp", "js", "jar", "m4", "php", "el", "pm", "lua", "class",
    "elc",
];

/// Legacy path heuristic retained for callers without a selected filter.
/// Use Decider::try_check for daemon-compatible package imports.
pub fn keep_entry(p: &str) -> bool {
    match p {
        s if s.starts_with("/usr/share") => {
            USR_SHARE_ALLOWED_EXTS.iter().any(|ext| s.ends_with(*ext)) || s.contains("/libexec/")
        }
        s if s.starts_with("/usr/src") => s.contains("/scripts/") || s.contains("/tools/objtool/"),
        s if s.starts_with("/usr/include") => false,
        _ => true,
    }
}
