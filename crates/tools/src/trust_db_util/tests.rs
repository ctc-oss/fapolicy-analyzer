// Copyright Concurrent Technologies Corporation 2026
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::os::unix::fs::symlink;
use tempfile::tempdir;

fn config(path: &Path) -> cfg::All {
    let mut cfg = cfg::All::default();
    cfg.system.trust_lmdb_path = path.display().to_string();
    cfg.system.trust_dir_path = path.join("trust.d").display().to_string();
    cfg.system.trust_file_path = path.join("fapolicyd.trust").display().to_string();
    cfg
}

fn invoke(cfg: &cfg::All, args: &[&str]) -> Result<String, Error> {
    let opts = Opts::try_parse_from(std::iter::once("tdb").chain(args.iter().copied())).unwrap();
    let mut output = Vec::new();
    run(opts, cfg, &mut output)?;
    Ok(String::from_utf8(output)?)
}

fn fixture(path: &Path, published: bool) {
    let env = Environment::new().set_max_dbs(4).open(path).unwrap();
    let legacy = env
        .create_db(Some(TRUST_LMDB_NAME), DatabaseFlags::DUP_SORT)
        .unwrap();
    let mut tx = env.begin_rw_txn().unwrap();
    tx.put(legacy, b"/stale", b"1 1 stale", WriteFlags::empty())
        .unwrap();
    tx.commit().unwrap();
    if published {
        let meta = env
            .create_db(Some("trust.meta"), DatabaseFlags::empty())
            .unwrap();
        let slot = env
            .create_db(Some("trust.slot_1"), DatabaseFlags::DUP_SORT)
            .unwrap();
        let mut tx = env.begin_rw_txn().unwrap();
        tx.put(
            meta,
            b"current",
            b"generation=6\nname=trust.slot_1\nentries=2\n",
            WriteFlags::empty(),
        )
        .unwrap();
        tx.put(
            slot,
            &path.join("first").display().to_string(),
            &format!("1 2 {}", "a".repeat(64)),
            WriteFlags::empty(),
        )
        .unwrap();
        tx.put(
            slot,
            &path.join("second").display().to_string(),
            &format!("2 3 {}", "b".repeat(64)),
            WriteFlags::empty(),
        )
        .unwrap();
        tx.commit().unwrap();
    }
}

#[test]
fn reads_use_selected_active_database_without_file_overlay() {
    let configured = tempdir().unwrap();
    let supplied = tempdir().unwrap();
    let cfg = config(configured.path());
    fixture(configured.path(), false);
    fixture(supplied.path(), true);
    fs::create_dir(&cfg.system.trust_dir_path).unwrap();
    fs::write(&cfg.system.trust_file_path, "/overlay 1 xyz\n").unwrap();
    let dir = supplied.path().to_str().unwrap();
    let first = format!("{dir}/first");
    let second = format!("{dir}/second");
    let before = fs::read(supplied.path().join("data.mdb")).unwrap();
    assert_eq!(invoke(&cfg, &["count"]).unwrap(), "1\n");
    assert_eq!(invoke(&cfg, &[dir, "count"]).unwrap(), "2\n");
    assert_eq!(
        invoke(&cfg, &[dir, "search", "--key", &first]).unwrap(),
        format!("1 2 {}\n", "a".repeat(64))
    );
    let dump = invoke(&cfg, &[dir, "dump"]).unwrap();
    assert_eq!(dump.lines().count(), 2);
    assert!(dump.contains(&format!("{first} 2 {}\n", "a".repeat(64))));
    assert!(dump.contains(&format!("{second} 3 {}\n", "b".repeat(64))));
    let check = invoke(&cfg, &[dir, "check"]).unwrap();
    assert!(check.contains(&format!("missing: {first}\n")));
    assert!(check.contains(&format!("missing: {second}\n")));
    assert!(!check.contains("/overlay"));
    assert!(!check.contains("/stale"));
    let alias = supplied.path().join("alias");
    symlink(supplied.path().join("data.mdb"), &alias).unwrap();
    assert!(invoke(&cfg, &[dir, "dump", "--outfile", alias.to_str().unwrap()]).is_err());
    assert_eq!(before, fs::read(supplied.path().join("data.mdb")).unwrap());
}

#[test]
fn all_mutations_refuse_configured_or_published_data_even_with_scratch() {
    let configured = tempdir().unwrap();
    let published = tempdir().unwrap();
    let cfg = config(configured.path());
    fixture(configured.path(), false);
    fixture(published.path(), true);
    for path in [configured.path(), published.path()] {
        let before = fs::read(path.join("data.mdb")).unwrap();
        let dir = path.to_str().unwrap();
        let alias = path.join("alias");
        symlink(path, &alias).unwrap();
        let cases: &[&[&str]] = &[
            &["--scratch", dir, "init", "--empty", "--force"],
            &[
                "--scratch",
                alias.to_str().unwrap(),
                "init",
                "--force",
                "--empty",
            ],
            &["--scratch", dir, "add", "/unused"],
            &["--scratch", dir, "del", "/stale"],
            &["--scratch", dir, "load", "/unused"],
            &["--scratch", dir, "clear"],
        ];
        for args in cases {
            assert!(
                matches!(invoke(&cfg, args), Err(ScratchOnly(_))),
                "{args:?}"
            );
            // Compare the whole data file, including the current publication.
            assert_eq!(before, fs::read(path.join("data.mdb")).unwrap());
        }
    }
}

#[test]
fn incomplete_generation_layout_cannot_be_initialized_as_scratch() {
    let configured = tempdir().unwrap();
    let cfg = config(configured.path());
    for name in ["trust.meta", "trust.slot_2"] {
        let dir = tempdir().unwrap();
        let env = Environment::new().set_max_dbs(1).open(dir.path()).unwrap();
        env.create_db(Some(name), DatabaseFlags::empty()).unwrap();
        drop(env);
        let lock = dir.path().join("lock.mdb");
        fs::remove_file(&lock).unwrap();
        let args = [
            "--scratch",
            dir.path().to_str().unwrap(),
            "init",
            "--force",
            "--empty",
        ];
        assert!(matches!(invoke(&cfg, &args), Err(ScratchOnly(_))));
        assert_eq!(lock.metadata().unwrap().mode() & 0o007, 0);
    }
}

#[test]
fn scratch_rejects_links_to_individual_database_files() {
    let configured = tempdir().unwrap();
    let cfg = config(configured.path());
    fixture(configured.path(), false);
    for name in ["data.mdb", "lock.mdb"] {
        let dir = tempdir().unwrap();
        let original = configured.path().join(name);
        let alias = dir.path().join(name);
        let args = ["--scratch", dir.path().to_str().unwrap(), "init", "--empty"];
        symlink(&original, &alias).unwrap();
        assert!(matches!(invoke(&cfg, &args), Err(ScratchOnly(_))));
        fs::remove_file(&alias).unwrap();
        fs::hard_link(&original, &alias).unwrap();
        assert!(matches!(invoke(&cfg, &args), Err(ScratchOnly(_))));
    }
}

#[test]
fn legacy_writes_require_explicit_directory_and_scratch_opt_in() {
    let configured = tempdir().unwrap();
    let scratch = tempdir().unwrap();
    let cfg = config(configured.path());
    let dir = scratch.path().to_str().unwrap();
    assert!(matches!(
        invoke(&cfg, &["--scratch", "init", "--empty"]),
        Err(ScratchOnly(_))
    ));
    assert!(matches!(
        invoke(&cfg, &[dir, "init", "--empty"]),
        Err(ScratchOnly(_))
    ));
    assert!(!scratch.path().join("data.mdb").exists());
    assert!(!configured.path().join("data.mdb").exists());
    invoke(&cfg, &["--scratch", dir, "init", "--empty"]).unwrap();
    for file in ["data.mdb", "lock.mdb"] {
        assert_eq!(
            scratch.path().join(file).metadata().unwrap().mode() & 0o077,
            0
        );
    }
    let file = scratch.path().join("example");
    fs::write(&file, b"abc").unwrap();
    let file = file.to_str().unwrap();
    invoke(&cfg, &["--scratch", dir, "add", file]).unwrap();
    assert!(matches!(invoke(&cfg, &[dir, "clear"]), Err(ScratchOnly(_))));
    assert!(invoke(&cfg, &[dir, "search", "--key", file])
        .unwrap()
        .starts_with("2 3 "));
    invoke(&cfg, &["--scratch", dir, "del", file]).unwrap();
    assert_eq!(
        invoke(&cfg, &[dir, "search", "--key", file]).unwrap(),
        "entry not found\n"
    );
    assert_eq!(invoke(&cfg, &[dir, "count"]).unwrap(), "0\n");
}

#[test]
fn count_dump_search_and_check_keep_every_duplicate_and_diagnostic() {
    let dir = tempdir().unwrap();
    let cfg = config(dir.path());
    let hash = "a".repeat(128);
    let key = format!("{hash}\0");
    let env = Environment::new().set_max_dbs(4).open(dir.path()).unwrap();
    let db = env
        .create_db(Some(TRUST_LMDB_NAME), DatabaseFlags::DUP_SORT)
        .unwrap();
    let mut tx = env.begin_rw_txn().unwrap();
    let values = [
        "0 2 abc", "1 2 aaa", "1 2 bbb", "2 2 ccc", "3 2 ddd", "99 2 eee",
    ];
    for value in values {
        tx.put(db, b"/same", &value, WriteFlags::empty()).unwrap();
    }
    tx.put(db, &key, b"2 5 aaa", WriteFlags::empty()).unwrap();
    tx.put(db, b"/bad", b"1 4 \xff\n", WriteFlags::empty())
        .unwrap();
    tx.commit().unwrap();
    drop(env);
    let dump = invoke(&cfg, &["dump"]).unwrap();
    assert_eq!(invoke(&cfg, &["count"]).unwrap(), "8\n");
    assert_eq!(dump.lines().count(), 8);
    assert!(dump.contains("3 /same 2 ddd"));
    assert!(dump.contains("Unsupported LMDB source ID 99"));
    assert!(dump.contains("Invalid LMDB digest"));
    let search = invoke(&cfg, &["search", "--key", "/same"]).unwrap();
    assert_eq!(search.lines().count(), values.len());
    for value in values {
        assert!(search.contains(value));
    }
    let opaque = invoke(&cfg, &["search", "--key", &hash]).unwrap();
    assert!(opaque.contains("Opaque SHA-512 key"));
    let check = invoke(&cfg, &["check"]).unwrap();
    assert!(check.contains("checked 8 active LMDB entries"));
    assert!(!check.contains(&format!("missing: {hash}")));
    assert!(check.contains(&format!("unverified: {hash}")));
}

#[test]
fn scratch_load_uses_complete_versioned_sources_before_writing() {
    let configured = tempdir().unwrap();
    let scratch = tempdir().unwrap();
    let source = tempdir().unwrap();
    let cfg = config(configured.path());
    let dir = scratch.path().to_str().unwrap();
    let input = source.path().to_str().unwrap();
    invoke(&cfg, &["--scratch", dir, "init", "--empty"]).unwrap();
    let sha = "a".repeat(64);
    let version = "# AUTOGENERATED FILE VERSION";
    let nested = source.path().join("vendor");
    fs::create_dir(&nested).unwrap();
    fs::write(
        nested.join("team"),
        format!("{version} 2\n/a%20b 1 {sha}\n/a b 2 {sha}\n"),
    )
    .unwrap();
    let last = source.path().join("z");
    fs::write(&last, format!("/ok 1 {sha}\n/bad")).unwrap();
    assert!(invoke(&cfg, &["--scratch", dir, "load", input]).is_err());
    assert_eq!(invoke(&cfg, &[dir, "count"]).unwrap(), "0\n");
    fs::write(last, format!("{version} 3\n/a%20b 3 {sha}\n/a b 4 {sha}\n")).unwrap();
    invoke(&cfg, &["--scratch", dir, "load", input]).unwrap();
    let dump = invoke(&cfg, &[dir, "dump"]).unwrap();
    assert_eq!(dump.lines().count(), 3);
    for expected in ["/a b 1", "/a b 4", "/a%20b 3"] {
        assert!(dump.contains(&format!("{expected} {sha}\n")), "{dump}");
    }
}

#[test]
fn check_reports_invalid_and_unreadable_entries_separately() {
    let dir = tempdir().unwrap();
    let cfg = config(dir.path());
    let env = Environment::new().set_max_dbs(1).open(dir.path()).unwrap();
    let db = env
        .create_db(Some(TRUST_LMDB_NAME), DatabaseFlags::DUP_SORT)
        .unwrap();
    let mut tx = env.begin_rw_txn().unwrap();
    let key = dir.path().to_str().unwrap();
    tx.put(
        db,
        &key,
        &format!("1 3 {}", "a".repeat(96)),
        WriteFlags::empty(),
    )
    .unwrap();
    tx.put(
        db,
        &key,
        &format!("1 3 {}", "b".repeat(128)),
        WriteFlags::empty(),
    )
    .unwrap();
    tx.commit().unwrap();
    drop(env);
    let check = invoke(&cfg, &["check"]).unwrap();
    assert!(check.contains(&format!("unverified: {key} (Unsupported digest length)")));
    assert!(check.contains(&format!("read error: {key}")));
    assert!(!check.contains("missing:"));
    assert!(check.contains("checked 2 active LMDB entries"));
}

#[test]
fn package_init_respects_selected_filter_and_validates_before_force() {
    let configured = tempdir().unwrap();
    let scratch = tempdir().unwrap();
    let dir = scratch.path().to_str().unwrap();
    let mut cfg = config(configured.path());
    let filter = configured.path().join("custom-filter.conf");
    let conf = configured.path().join("fapolicyd.conf");
    cfg.system.trust_filter_conf_path = filter.display().to_string();
    cfg.system.config_file_path = conf.display().to_string();
    cfg.system.system_trust_path = configured
        .path()
        .join("missing-rpmdb")
        .display()
        .to_string();
    fixture(scratch.path(), false);
    let before = invoke(&cfg, &[dir, "dump"]).unwrap();

    let args = ["--scratch", dir, "init", "--force"];
    assert!(invoke(&cfg, &args).is_err());
    fs::write(&filter, "+ /\n  - missing-parent\n").unwrap();
    let reason = invoke(&cfg, &args).unwrap_err().to_string();
    assert!(
        reason.contains("custom-filter.conf") && reason.contains("Line 2"),
        "{reason}"
    );
    fs::write(&filter, "- /bin/tool\n+ /\n").unwrap();
    let selected = package_filter(&cfg).unwrap();
    assert!(!selected.try_check("/bin/tool").unwrap());
    assert!(selected.try_check("/usr/share/allowed").unwrap());

    fs::write(&conf, "rpm_sha256_only = invalid\n").unwrap();
    let reason = invoke(&cfg, &args).unwrap_err().to_string();
    assert!(reason.contains("fapolicyd.conf"), "{reason}");
    fs::write(&conf, "rpm_sha256_only = 1\n").unwrap();
    assert!(invoke(&cfg, &args)
        .unwrap_err()
        .to_string()
        .contains("missing-rpmdb"));
    assert_eq!(invoke(&cfg, &[dir, "dump"]).unwrap(), before);
}

#[test]
fn package_writes_are_atomic_and_preserve_distinct_unsorted_values() {
    let configured = tempdir().unwrap();
    let scratch = tempdir().unwrap();
    let dir = scratch.path();
    let long = format!("/{}", "a".repeat(600));
    let first = Trust::new("/tool", 1, &"a".repeat(64));
    let other = Trust::new("/tool", 2, &"b".repeat(64));
    let opaque = Trust::new(&long, 3, &"c".repeat(64));
    {
        let env = open_scratch(dir, configured.path()).unwrap();
        initialize(
            &env,
            true,
            1,
            &[other, first.clone(), opaque, first.clone()],
        )
        .unwrap();
        let invalid = Trust::new("", 1, &first.hash);
        assert!(initialize(&env, true, 1, &[first, invalid]).is_err());
    }
    let rows = load::lookup(dir, b"/tool").unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.source_id() == Some(1)));
    assert_eq!(load::lookup(dir, long.as_bytes()).unwrap().len(), 1);
}
