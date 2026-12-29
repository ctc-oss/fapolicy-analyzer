/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_trust::db::{Rec, DB};
use fapolicy_trust::source::TrustSource::DFile;
use fapolicy_trust::write;
use std::error::Error;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::{fs, io};
use tempfile::NamedTempFile;

#[test]
fn test_dir_single_file() -> Result<(), Box<dyn Error>> {
    let mut db = DB::new();
    let expected = r#"/foo 0 0000000000000000000000000000000000000000000000000000000000000000"#;

    let mut rec: Rec = expected.parse()?;
    rec.source = Some(DFile("test-00.trust".to_string()));
    db.put(rec);

    let etc_fapolicyd = tempfile::tempdir()?.keep();
    let trust_d = tempfile::tempdir_in(&etc_fapolicyd)?.keep();
    let trust_f = etc_fapolicyd.join("fapolicyd.trust");
    write::db(&db, &trust_d, Some(&trust_f))?;

    let expected_file = trust_d.join("test-00.trust");
    let actual = read_string(&expected_file)?;
    assert_eq!(expected, actual.trim());

    Ok(())
}

#[test]
fn test_dir_and_file() -> Result<(), Box<dyn Error>> {
    let mut db = DB::new();
    let expected1 = r#"/foo 0 0000000000000000000000000000000000000000000000000000000000000000"#;
    let expected2 = r#"/bar 0 0000000000000000000000000000000000000000000000000000000000000000"#;

    let mut rec1: Rec = expected1.parse()?;
    rec1.source = Some(DFile("test-00.trust".to_string()));
    db.put(rec1);
    db.put(expected2.parse()?);

    let etc_fapolicyd = tempfile::tempdir()?.keep();
    let trust_d = tempfile::tempdir_in(&etc_fapolicyd)?.keep();
    let trust_f = etc_fapolicyd.join("fapolicyd.trust");
    write::db(&db, &trust_d, Some(&trust_f))?;

    let expected_file = trust_d.join("test-00.trust");
    let actual = read_string(&expected_file)?;
    assert_eq!(expected1, actual.trim());

    let actual = read_string(&trust_f)?;
    assert_eq!(expected2, actual.trim());

    Ok(())
}

#[test]
fn proper_file_count() -> Result<(), Box<dyn Error>> {
    let mut db = DB::new();

    let mut rec: Rec =
        "/foo 0 0000000000000000000000000000000000000000000000000000000000000000".parse()?;
    rec.source = Some(DFile("00.trust".to_string()));
    db.put(rec);

    let mut rec: Rec =
        "/bar 0 0000000000000000000000000000000000000000000000000000000000000000".parse()?;
    rec.source = Some(DFile("00.trust".to_string()));
    db.put(rec);

    let mut rec: Rec =
        "/baz 0 0000000000000000000000000000000000000000000000000000000000000000".parse()?;
    rec.source = Some(DFile("00.trust".to_string()));
    db.put(rec);

    let etc_fapolicyd = tempfile::tempdir()?.keep();
    let trust_d = tempfile::tempdir_in(&etc_fapolicyd)?.keep();
    let trust_f = etc_fapolicyd.join("fapolicyd.trust");
    write::db(&db, &trust_d, Some(&trust_f))?;

    assert_eq!(fs::read_dir(trust_d)?.count(), 1);

    Ok(())
}

#[test]
fn test_dir_and_file_overwrite_1() -> Result<(), Box<dyn Error>> {
    let mut db = DB::new();

    let expected = "/foo 0 0000000000000000000000000000000000000000000000000000000000000000";

    // foo get added from 00.trust
    let mut rec: Rec = expected.parse()?;
    rec.source = Some(DFile("00.trust".to_string()));
    db.put(rec);

    // foo gets added later with no source
    let mut rec: Rec = expected.parse()?;
    rec.source = None;
    db.put(rec);

    let etc_fapolicyd = tempfile::tempdir()?.keep();
    let trust_d = tempfile::tempdir_in(&etc_fapolicyd)?.keep();
    let trust_f = etc_fapolicyd.join("fapolicyd.trust");
    write::db(&db, &trust_d, Some(&trust_f))?;

    // trust file should contain the foo entry
    let trust_f = etc_fapolicyd.join("fapolicyd.trust");
    let actual = read_string(&trust_f)?;
    assert_eq!(expected, actual.trim());

    // should be no trust.d entries
    assert_eq!(fs::read_dir(trust_d)?.count(), 0);

    Ok(())
}

#[test]
fn test_dir_and_file_overwrite_2() -> Result<(), Box<dyn Error>> {
    let mut db = DB::new();

    let expected = "/foo 0 0000000000000000000000000000000000000000000000000000000000000000";

    // foo gets added with no source
    let mut rec: Rec = expected.parse()?;
    rec.source = None;
    db.put(rec);

    // foo get added later from 00.trust
    let mut rec: Rec = expected.parse()?;
    rec.source = Some(DFile("00.trust".to_string()));
    db.put(rec);

    let etc_fapolicyd = tempfile::tempdir()?.keep();
    let trust_d = tempfile::tempdir_in(&etc_fapolicyd)?.keep();
    let trust_f = NamedTempFile::new_in(&etc_fapolicyd)?;
    write::db(&db, &trust_d, Some(trust_f.path()))?;

    // should be one trust.d entries and trust file should exist
    assert_eq!(fs::read_dir(&trust_d)?.count(), 1);
    assert!(trust_f.path().exists());

    // 00 trust should contain the foo entry
    let trust_00 = trust_d.join("00.trust");
    let actual = read_string(&trust_00)?;
    assert_eq!(expected, actual.trim());

    // trust file should be empty
    let actual = read_string(trust_f.path())?;
    assert!(actual.is_empty());

    Ok(())
}

fn read_string(from: &Path) -> Result<String, io::Error> {
    let mut reader = File::open(from).map(BufReader::new)?;
    let mut actual = String::new();
    reader.read_to_string(&mut actual)?;
    Ok(actual)
}

use fapolicy_trust::load::trust_db;
use fapolicy_trust::ops::Changeset;
use fapolicy_trust::read::TrustFile;
use lmdb::{DatabaseFlags, Environment};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

#[test]
fn migration_is_once_per_edited_origin_and_does_not_recreate_other_files(
) -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("trust.d");
    let group = dir.join("nested");
    fs::create_dir_all(&group)?;
    let primary = root.path().join("local.trust");
    let other = dir.join("other.trust");
    let nested = group.join("site");
    let v2 = "# AUTOGENERATED FILE VERSION 2\n";
    let hash = "a".repeat(64);
    let data = format!("{v2}# keep me\n\n/a%2520b 0 {hash}\n/a%20b 01 {hash}\n/a b 3 {hash}\n");
    for f in [&primary, &other, &nested] {
        fs::write(f, &data)?;
    }
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o640))?;
    let untouched = other.metadata()?;
    let before = nested.metadata()?;
    {
        let env = Environment::new().set_max_dbs(2).open(root.path())?;
        env.create_db(Some("trust.db"), DatabaseFlags::DUP_SORT)?;
    }
    let load = || trust_db(root.path(), &dir, Some(&primary));
    let sample = root.path().join("two words %20");
    fs::write(&sample, b"abc")?;
    let path = sample.to_str().unwrap();
    // Targets before 2.0.3 load a fragment even if its name matches
    // the pattern reserved by newer releases. Preserve that input.
    let legacy = dir.join(".fapolicyd-tmp-aZ08B7");
    fs::write(&legacy, &data)?;
    let older = fapolicy_trust::load::trust_db_for(root.path(), &dir, Some(&primary), false)?;
    let mut edit = Changeset::new();
    edit.add_to(path, "nested/site");
    let previous = edit.try_apply_in(older, &dir)?;
    assert_eq!(
        write::destinations(&previous, &dir, Some(&primary))?,
        [nested.as_path()]
    );
    let draft = edit.try_apply_in(load()?, &dir)?;
    assert_eq!(
        write::destinations(&draft, &dir, Some(&primary))?,
        [nested.as_path()]
    );
    write::db(&draft, &dir, Some(&primary))?;
    let new = nested.metadata()?;
    assert_eq!(
        (new.mode(), new.uid(), new.gid()),
        (before.mode(), before.uid(), before.gid())
    );
    let saved = fs::read_to_string(&nested)?;
    assert!(saved.starts_with("# AUTOGENERATED FILE VERSION 3\n# keep me\n\n/a%20b 0 "));
    assert!(saved.contains(&format!(
        "{path} 3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n"
    )));
    assert_eq!(TrustFile::parse(saved.as_bytes())?.records().count(), 3);
    let mut restore = Changeset::new();
    restore.del(path);
    restore.add(path);
    let restored = restore.try_apply_in(load()?, &dir)?;
    assert!(write::destinations(&restored, &dir, Some(&primary))?.is_empty());
    let mut ambiguous = Changeset::new();
    ambiguous.del("/a b");
    assert!(ambiguous.try_apply_in(load()?, &dir).is_err());
    let mut remove = Changeset::new();
    remove.del_from(path, "nested/site");
    remove.del_from("/a b", "nested/site");
    write::db(&remove.try_apply_in(load()?, &dir)?, &dir, Some(&primary))?;
    assert_eq!(
        fs::read_to_string(&nested)?,
        format!("# AUTOGENERATED FILE VERSION 3\n# keep me\n\n/a%20b 0 {hash}\n")
    );
    assert_eq!(fs::read_to_string(&primary)?, data);
    assert_eq!(fs::read_to_string(&other)?, data);
    assert_eq!(other.metadata()?.ino(), untouched.ino());
    assert_eq!(other.metadata()?.modified()?, untouched.modified()?);
    let stale = edit.try_apply_in(load()?, &dir)?;
    fs::write(&other, b"# external edit\n")?;
    assert!(write::db(&stale, &dir, Some(&primary)).is_err());
    assert_eq!(fs::read(&other)?, b"# external edit\n");
    assert!(!fs::read_to_string(&nested)?.contains(path));
    Ok(())
}

#[test]
fn refuse_special_files_unsafe_names_and_linked_destinations() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("trust.d");
    fs::create_dir(&dir)?;
    let sample = root.path().join("data");
    fs::write(&sample, b"abc")?;
    let fifo = root.path().join("fifo");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()?
        .success());
    for special in [&fifo, &dir] {
        let mut bad = Changeset::new();
        bad.add(sample.to_str().unwrap());
        bad.add(special.to_str().unwrap());
        assert!(bad.try_apply(DB::new()).is_err());
    }
    for name in [
        "../x",
        "/x",
        ".",
        "..",
        "nested/new",
        "a\nb",
        ".fapolicyd-tmp-aZ08B7",
        "data.mdb",
    ] {
        let mut bad = Changeset::new();
        bad.add_to(sample.to_str().unwrap(), name);
        assert!(bad.try_apply_in(DB::new(), &dir).is_err(), "{name}");
    }
    let mut edit = Changeset::new();
    edit.add(sample.to_str().unwrap());
    let draft = edit.try_apply(DB::new())?;
    let primary = root.path().join("primary");
    let linked = root.path().join("target");
    fs::write(&linked, b"# preserve\n")?;
    symlink(&linked, &primary)?;
    assert!(write::db(&draft, &dir, Some(&primary)).is_err());
    assert!(primary.is_symlink());
    fs::remove_file(&primary)?;
    fs::hard_link(&linked, &primary)?;
    assert!(write::db(&draft, &dir, Some(&primary)).is_err());
    assert_eq!(fs::read(&linked)?, b"# preserve\n");
    assert_eq!(fs::read_dir(&dir)?.count(), 0);
    Ok(())
}
