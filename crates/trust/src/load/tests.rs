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
