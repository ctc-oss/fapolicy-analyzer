/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::*;
use lmdb::{DatabaseFlags, WriteFlags};
use tempfile::tempdir;

const SLOT: &str = "trust.slot_1";
const CURRENT: &str =
    "generation=7\nname=trust.slot_1\nentries=2\npublish_time=123\npage_size=4096\n";

fn environment(path: &Path) -> Environment {
    Environment::new().set_max_dbs(8).open(path).unwrap()
}

fn records(env: &Environment, name: &str, paths: &[&str]) -> Database {
    let db = env.create_db(Some(name), DatabaseFlags::DUP_SORT).unwrap();
    let mut tx = env.begin_rw_txn().unwrap();
    for key in paths {
        tx.put(db, key, b"1 12 abc", WriteFlags::empty()).unwrap();
    }
    tx.commit().unwrap();
    db
}

fn metadata(env: &Environment, key: &[u8], value: &str) -> Database {
    let meta = env
        .create_db(Some(META_DB), DatabaseFlags::empty())
        .unwrap();
    let mut tx = env.begin_rw_txn().unwrap();
    tx.put(meta, &key, &value, WriteFlags::empty()).unwrap();
    tx.commit().unwrap();
    meta
}

#[test]
fn absent_environment_is_not_created() {
    let dir = tempdir().unwrap();
    assert!(matches!(from_lmdb(dir.path()), Err(LmdbNotFound(_))));
    assert!(!dir.path().join("data.mdb").exists());
}

#[test]
fn read_only_open_recreates_private_reader_lock() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    records(&environment(dir.path()), LEGACY_DB, &["/legacy"]);
    let lock = dir.path().join("lock.mdb");
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(from_lmdb(dir.path()).unwrap().len(), 1);
    assert_eq!(lock.metadata().unwrap().permissions().mode() & 0o007, 0);
}

#[test]
fn read_only_data_file_and_permission_errors() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    records(&environment(dir.path()), LEGACY_DB, &["/legacy"]);
    let file = dir.path().join("data.mdb");
    fs::set_permissions(&file, Permissions::from_mode(0o400)).unwrap();
    assert!(from_lmdb(dir.path()).unwrap().get("/legacy").is_some());
    fs::set_permissions(&file, Permissions::from_mode(0o000)).unwrap();
    // Privileged test runners may bypass permission checks.
    if fs::File::open(&file).is_err() {
        assert!(matches!(
            from_lmdb(dir.path()),
            Err(LmdbPermissionDenied(_))
        ));
    }
}

#[test]
fn legacy_when_metadata_db_or_current_key_is_absent() {
    let dir = tempdir().unwrap();
    records(&environment(dir.path()), LEGACY_DB, &["/legacy"]);
    assert!(from_lmdb(dir.path()).unwrap().get("/legacy").is_some());

    // A terminating NUL would be a different LMDB key.
    metadata(&environment(dir.path()), b"current\0", CURRENT);
    assert!(from_lmdb(dir.path()).unwrap().get("/legacy").is_some());
}

#[test]
fn empty_publication_does_not_fall_back_to_legacy() {
    let dir = tempdir().unwrap();
    let env = environment(dir.path());
    records(&env, LEGACY_DB, &["/stale"]);
    records(&env, SLOT, &[]);
    metadata(&env, b"current", "generation=4\nname=trust.slot_1");
    drop(env);
    assert!(from_lmdb(dir.path()).unwrap().is_empty());
}

#[test]
fn invalid_metadata_or_missing_slot_is_an_error_even_with_legacy_records() {
    let dir = tempdir().unwrap();
    records(&environment(dir.path()), LEGACY_DB, &["/stale"]);
    for value in ["name=trust.slot_1", "generation=1\nname=", CURRENT] {
        metadata(&environment(dir.path()), b"current", value);
        assert!(matches!(from_lmdb(dir.path()), Err(Error::MetaError(_))));
    }
}

#[test]
fn reader_keeps_its_generation_until_refresh() {
    let dir = tempdir().unwrap();
    let env = environment(dir.path());
    records(&env, LEGACY_DB, &["/stale"]);
    let old = records(&env, SLOT, &["/a", "/b"]);
    records(&env, "trust.slot_2", &["/new"]);
    let meta = metadata(&env, b"current", CURRENT);
    {
        let tx = env.begin_ro_txn().unwrap();
        let (db, publication) = active_db(&tx).unwrap();
        let publication = publication.unwrap();
        assert_eq!(publication.generation, 7);
        assert_eq!(publication.entries, Some(2));
        assert_eq!(publication.publish_time, Some(123));
        let mut cursor = tx.open_ro_cursor(db).unwrap();
        let mut keys = cursor.iter().map(|(key, _)| key);
        assert_eq!(keys.next().unwrap(), b"/a");

        // All writer handles were opened before the read transaction.
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut writer = env.begin_rw_txn().unwrap();
                writer
                    .put(
                        meta,
                        b"current",
                        b"generation=8\nname=trust.slot_2",
                        WriteFlags::empty(),
                    )
                    .unwrap();
                writer.clear_db(old).unwrap();
                writer.commit().unwrap();
            });
        });
        assert_eq!(keys.next().unwrap(), b"/b");
        assert!(keys.next().is_none());
    }
    drop(env);
    let refreshed = from_lmdb(dir.path()).unwrap();
    assert_eq!(refreshed.len(), 1);
    assert!(refreshed.get("/new").is_some());
}

#[test]
fn refresh_reopens_a_replaced_environment_without_a_legacy_db() {
    let root = tempdir().unwrap();
    let path = root.path().join("current");
    std::fs::create_dir(&path).unwrap();
    records(&environment(&path), LEGACY_DB, &["/old"]);
    metadata(
        &environment(&path),
        b"current",
        "generation=1\nname=trust.db\n",
    );
    assert!(from_lmdb(&path).unwrap().get("/old").is_some());

    // A 2.0.1 restart can republish generation 1 in slot 0 with no trust.db.
    std::fs::rename(&path, root.path().join("old")).unwrap();
    std::fs::create_dir(&path).unwrap();
    records(&environment(&path), "trust.slot_0", &["/replacement"]);
    metadata(
        &environment(&path),
        b"current",
        "generation=1\nname=trust.slot_0\nentries=1\npublish_time=1798042891\n",
    );
    let refreshed = from_lmdb(&path).unwrap();
    assert_eq!(refreshed.len(), 1);
    assert!(refreshed.get("/replacement").is_some());
}

fn fixture(path: &Path, pairs: &[(&[u8], &[u8])]) {
    let env = environment(path);
    let db = records(&env, SLOT, &[]);
    metadata(&env, b"current", "generation=7\nname=trust.slot_1\n");
    let mut tx = env.begin_rw_txn().unwrap();
    for (key, value) in pairs {
        tx.put(db, key, value, WriteFlags::empty()).unwrap();
    }
    tx.commit().unwrap();
}

#[test]
fn published_origins_and_duplicates_survive_edits_and_late_checks() {
    use crate::ops::Changeset;
    use crate::stat::Status;
    use std::fs;

    let dir = tempdir().unwrap();
    let path = dir.path().join("same name");
    let path = path.to_str().unwrap();
    let key = path.as_bytes();
    let hash = "a".repeat(64);
    let primary = dir.path().join("primary");
    fs::write(&primary, format!("{path} 42 {hash}\n")).unwrap();
    let values = [0, 1, 2, 3].map(|id| format!("{id} 2 {hash}"));
    let other = format!("1 3 {hash}");
    fixture(
        dir.path(),
        &[
            (key, values[0].as_bytes()),
            (key, values[1].as_bytes()),
            (key, other.as_bytes()),
            (key, values[2].as_bytes()),
            (key, values[3].as_bytes()),
        ],
    );
    let mut db = trust_db(dir.path(), &dir.path().join("trust.d"), Some(&primary)).unwrap();
    let rows = lookup(dir.path(), key).unwrap();
    assert_eq!(rows, db.active_for(path));
    assert_eq!(rows.len(), 5);
    assert_eq!(db.len(), 6);
    assert_eq!(db.iter().count(), db.len());
    assert!(rows.iter().all(|r| r.is_system() && !r.is_ancillary()));
    assert_eq!(
        rows.iter().map(Rec::source_id).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(1), Some(2), Some(3)]
    );
    assert_eq!(
        rows.iter().map(Rec::origin).collect::<Vec<_>>(),
        ["Unknown", "RPM", "RPM", "File", "Debian"]
    );
    assert_eq!(db.editable().next().unwrap().1.trusted.size, 42);
    // A result for the second RPM candidate cannot mark its sibling or a draft.
    db.merge_status(rows[2].clone().checked());
    assert!(matches!(db.active()[2].status, Some(Status::Missing(_))));
    assert_eq!(db.values().iter().filter(|r| r.status.is_some()).count(), 1);
    let mut changes = Changeset::new();
    changes.del(path);
    let draft = changes.try_apply(db.clone()).unwrap();
    assert_eq!(draft.active(), db.active());
    assert_eq!(draft.editable().count(), 0);
    assert_eq!(db.editable().count(), 1);
    assert_eq!(lookup(dir.path(), key).unwrap(), rows);
}

#[test]
fn malformed_active_rows_are_visible_without_filesystem_checks() {
    let dir = tempdir().unwrap();
    let pairs: &[(&[u8], &[u8])] = &[
        (b"/future", b"99 10 abc"),
        (b"/unknown", b"no separators"),
        (b"/missing", b"1 0"),
        (b"/value", b"1 4 \xff"),
        (b"/path\xff", b"1 4 abc"),
        (b"/nul\0", b"1 4 abc"),
        (b"relative", b"1 4 abc"),
        (b"/overflow", b"2 18446744073709551616 abc"),
        (b"/negative", b"1 -1 abc"),
        (b"/trailing", b"1 1 aaa ignored"),
    ];
    fixture(dir.path(), pairs);
    let db = from_lmdb(dir.path()).unwrap();
    assert_eq!(db.active().len(), pairs.len());
    assert_eq!(db.get("/future").unwrap().source_id(), Some(99));
    for &(key, value) in pairs {
        let result = lookup(dir.path(), key).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].raw_entry(), Some((key, value)));
    }
    let checked = crate::check::disk_sync(&db).unwrap();
    assert_eq!(checked.active(), db.active());
    for rec in checked.active() {
        assert!(!rec.is_verifiable());
        assert!(rec.msg.is_some());
        assert!(Rec::status_check(rec.clone()).unwrap().status.is_none());
    }
}

#[test]
fn ordinary_paths_and_opaque_keys_with_the_same_length_are_distinct() {
    let dir = tempdir().unwrap();
    let path = format!("/{}", "x".repeat(128));
    let long = format!("/{}", "y".repeat(4096));
    let digest = fapolicy_util::sha::sha512_digest(long.as_bytes()).unwrap();
    let key = format!("{digest}\0");
    assert_eq!(path.len(), key.len());
    let value = format!("1 1 {}", "a".repeat(64));
    fixture(
        dir.path(),
        &[
            (path.as_bytes(), value.as_bytes()),
            (key.as_bytes(), value.as_bytes()),
        ],
    );
    let db = from_lmdb(dir.path()).unwrap();
    assert!(db.get(&path).unwrap().is_verifiable());
    let opaque = db.get(&digest).unwrap();
    assert!(!opaque.is_verifiable());
    assert!(opaque.msg.as_ref().unwrap().contains("SHA-512"));
    assert!(opaque.clone().checked().status.is_none());
    for query in [&key, &long, &digest] {
        let rows = lookup(dir.path(), query.as_bytes()).unwrap();
        assert_eq!(rows, std::slice::from_ref(opaque));
    }
}

#[test]
fn padded_legacy_digest_and_trailing_path_spaces_are_preserved() {
    // Regression for #1038. Padding belongs to the value, never the key.
    let hash = "8c0a49af5a6fc7bd9a0bba09f1e8a6e9";
    let key = "/etc/cron.daily/google-earth-pro ";
    for padding in ["", "                               "] {
        let value = format!("1 25456 {padding}{hash}{padding}");
        let row = record::decode(key.as_bytes(), value.as_bytes());
        assert_eq!(row.trusted, crate::Trust::new(key, 25456, hash));
        assert_eq!(row.raw_entry(), Some((key.as_bytes(), value.as_bytes())));
        assert!(row.is_verifiable());
    }
}

#[test]
fn padded_package_and_file_digests_use_their_individual_backends() {
    use crate::stat::Status;
    let dir = tempdir().unwrap();
    let path = dir.path().join("pkg");
    std::fs::write(&path, b"abc").unwrap();
    let key = path.to_str().unwrap().as_bytes();
    let sha512 = fapolicy_util::sha::sha512_digest(&b"abc"[..]).unwrap();
    let package = format!("1 3 {sha512}");
    let file = format!("2 3 {sha512}");
    let debian = b"3 3                   900150983cd24fb0d6963f7d28e17f72  ";
    fixture(
        dir.path(),
        &[
            (key, package.as_bytes()),
            (key, file.as_bytes()),
            (key, debian),
        ],
    );
    let checked = crate::check::disk_sync(&from_lmdb(dir.path()).unwrap()).unwrap();
    let rows = checked.active();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].algorithm(), Some("SHA-512"));
    assert!(matches!(rows[0].status, Some(Status::Trusted(..))));
    assert!(!rows[1].is_verifiable());
    assert!(rows[1].msg.as_ref().unwrap().contains("SHA-256"));
    assert!(rows[1].status.is_none());
    assert_eq!(rows[2].origin(), "Debian");
    assert_eq!(rows[2].algorithm(), Some("MD5"));
    assert!(
        matches!(rows[2].status, Some(Status::Trusted(..)))
            || rows[2]
                .msg
                .as_ref()
                .is_some_and(|msg| msg.contains("unavailable"))
    );
}

#[test]
fn refresh_reopens_the_current_slot_even_without_file_edits() {
    let dir = tempdir().unwrap();
    {
        let env = environment(dir.path());
        records(&env, LEGACY_DB, &["/old"]);
        records(&env, SLOT, &["/one", "/two"]);
    }
    let old = from_lmdb(dir.path()).unwrap();
    let mut target = old.clone();
    metadata(&environment(dir.path()), b"current", CURRENT);
    assert!(refresh_published(dir.path(), &mut target, &old).unwrap());
    assert_eq!(target.active().len(), 2);
    assert!(target.active_for("/old").is_empty());
    assert_eq!(old.active_for("/old").len(), 1);
}
