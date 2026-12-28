/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use assert_matches::assert_matches;
use fapolicy_daemon::conf::config::{DatabaseSize, Entry, IntegritySource, TrustBackend};
use fapolicy_daemon::conf::from_file;
use fapolicy_daemon::Config;

#[test]
fn parse_default_config() {
    let db = &from_file("tests/data/default.conf").expect("load");
    let x: Config = db.into();
    assert!(!x.permissive.get().unwrap());
    assert_eq!(*x.nice_val.get().unwrap(), 14);
    assert_eq!(*x.q_size.get().unwrap(), 800);
    assert_eq!(*x.uid.get().unwrap(), "fapolicyd");
    assert_eq!(*x.gid.get().unwrap(), "fapolicyd");
    assert!(*x.do_stat_report.get().unwrap());
    assert!(*x.detailed_report.get().unwrap());
    assert_eq!(*x.db_max_size.get().unwrap(), DatabaseSize::FixedMiB(50));
    assert_eq!(*x.subj_cache_size.get().unwrap(), 1549);
    assert_eq!(*x.obj_cache_size.get().unwrap(), 8191);
    assert_eq!(
        *x.watch_fs.get().unwrap(),
        splits("ext2,ext3,ext4,tmpfs,xfs,vfat,iso9660,btrfs")
    );
    assert_eq!(
        *x.trust.get().unwrap(),
        vec![TrustBackend::Rpm, TrustBackend::File]
    );
    assert_eq!(*x.integrity.get().unwrap(), IntegritySource::None);
    assert_eq!(
        *x.syslog_format.get().unwrap(),
        splits("rule,dec,perm,auid,pid,exe,:,path,ftype,trust")
    );
    assert!(!x.rpm_sha256_only.get().unwrap());
    assert!(!x.allow_filesystem_mark.get().unwrap());
}

#[test]
fn parse_empty_config() {
    let db = &from_file("tests/data/empty.conf").expect("load");
    assert!(db.is_empty());

    let x: Config = db.into();
    assert!(x.permissive.get().is_none());
    assert!(x.nice_val.get().is_none());
    assert!(x.q_size.get().is_none());
    assert!(x.uid.get().is_none());
    assert!(x.gid.get().is_none());
    assert!(x.do_stat_report.get().is_none());
    assert!(x.detailed_report.get().is_none());
    assert!(x.db_max_size.get().is_none());
    assert!(x.subj_cache_size.get().is_none());
    assert!(x.obj_cache_size.get().is_none());
    assert!(x.detailed_report.get().is_none());
    assert!(x.watch_fs.get().is_none());
    assert!(x.trust.get().is_none());
    assert!(x.integrity.get().is_none());
    assert!(x.syslog_format.get().is_none());
    assert!(x.rpm_sha256_only.get().is_none());
    assert!(x.allow_filesystem_mark.get().is_none());
}

#[test]
fn parse_bad_config() {
    let db = &from_file("tests/data/bad-values.conf").expect("load");
    let x: Config = db.into();
    assert_matches!(x.permissive, Entry::Invalid(str) if str == "true");

    // valid values will be parsed even with bad data present
    assert_matches!(x.db_max_size, Entry::Valid(DatabaseSize::FixedMiB(50)));
}

fn splits(s: &str) -> Vec<String> {
    s.split(',').map(String::from).collect::<Vec<_>>()
}

#[test]
fn round_trip_exact_configuration_text() {
    use fapolicy_daemon::conf::write;
    let file = tempfile::NamedTempFile::new().unwrap();
    for original in [
        "\n\n  # header  \r\n\t\npermissive    = 0  \r\nuid = nobody",
        "permissive = 0\n\n\n",
        "",
    ] {
        std::fs::write(file.path(), original).unwrap();
        let db = from_file(file.path().to_str().unwrap()).unwrap();
        assert_eq!(db.text(), original);
        assert_eq!(db.iter().count(), original.lines().count());
        write::db(&db, file.path()).unwrap();
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), original);
    }
}

#[test]
fn editing_one_value_keeps_the_rest_of_the_input() {
    use fapolicy_daemon::conf::{ops::Changeset, write};
    let file = tempfile::NamedTempFile::new().unwrap();
    let source = "\n# retain spacing  \nuid = nobody\n\npermissive   = 0\n";
    std::fs::write(file.path(), source).unwrap();
    let db = from_file(file.path().to_str().unwrap()).unwrap();
    let edited = db.text().replace("= 0", "= 1");
    let mut changes = Changeset::default();
    changes.set(&edited).unwrap();
    write::db(changes.apply(), file.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(file.path()).unwrap(),
        source.replace("= 0", "= 1")
    );
}

#[test]
fn retain_unrecognized_and_repeated_lines_for_inspection() {
    use fapolicy_daemon::conf::ops::Changeset;
    let raw = "\r\n# heading\nuid = root\nuid = nobody\nunknown = raw!  \nnot an assignment";
    let mut changes = Changeset::default();
    let db = changes.set(raw).unwrap();
    assert_eq!(db.text(), raw);
    assert_eq!(db.iter().count(), raw.lines().count());
    assert!(!db.is_valid());
}

#[test]
fn automatic_sizing_follows_the_target_parser() {
    use fapolicy_daemon::conf::{ops::Changeset, Severity, ValidationTarget};
    use fapolicy_daemon::version::parse_version;
    let mut change = Changeset::default();
    let db = change.set("# sizing\ndb_max_size = auto\n").unwrap();
    assert!(db.is_valid());
    assert_eq!(
        db.publication_error(Default::default()).unwrap().severity,
        Severity::DraftOnly
    );
    for (release, supported) in [("1.4.1", false), ("1.4.2", true), ("2.0.3", true)] {
        let target = ValidationTarget {
            version: &parse_version(release).unwrap(),
            ..Default::default()
        };
        let error = db.publication_error(target);
        assert_eq!(error.is_none(), supported);
        if let Some(error) = error {
            assert_eq!(error.line, 2);
            assert_eq!(error.severity, Severity::Error);
            assert!(error.message.contains("1.4.2"));
        }
    }
}

#[test]
fn database_size_round_trips_without_replacing_overrides() {
    use fapolicy_daemon::conf::{ops::Changeset, write};
    use DatabaseSize::{Auto, FixedMiB};
    let template = include_str!("data/compatibility/v1.6/fapolicyd.conf");
    let file = tempfile::NamedTempFile::new().unwrap();
    for (value, expected) in [("auto", Auto), ("50", FixedMiB(50)), ("100", FixedMiB(100))] {
        let source = template.replace("db_max_size = auto", &format!("db_max_size = {value}"));
        let edited = source.replace("nice_val = 14", "nice_val = 15");
        let mut change = Changeset::default();
        let db = change.set(&edited).unwrap();
        assert_matches!(Config::from(db).db_max_size, Entry::Valid(v) if v == expected);
        write::db(db, file.path()).unwrap();
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), edited);
    }
    for bad in ["AUTO", "Auto", "-1", "4294967296"] {
        let mut change = Changeset::default();
        let db = change.set(&format!("db_max_size = {bad}\n")).unwrap();
        let message = db.first_error(Default::default()).unwrap().message;
        assert!(message.contains("db_max_size") && message.contains("auto"));
        assert!(!db.is_valid());
        assert_matches!(Config::from(db).db_max_size, Entry::Invalid(v) if v == bad);
    }
}

#[test]
fn shipped_sizing_defaults_are_versioned_separately_from_parser_support() {
    use fapolicy_daemon::fapolicyd::Version;
    use fapolicy_daemon::version::parse_version;
    use DatabaseSize::{Auto, FixedMiB};
    for (release, queue, database, subject) in [
        ("1.3", 640, FixedMiB(50), 1549),
        ("1.3.2", 800, FixedMiB(50), 1549),
        ("1.3.5", 800, FixedMiB(100), 1549),
        ("1.3.6", 800, FixedMiB(100), 4099),
        ("1.4.2", 800, FixedMiB(100), 4099),
        ("1.5", 800, FixedMiB(100), 4099),
        ("1.6", 800, Auto, 4099),
        ("2.0.3", 800, Auto, 4099),
    ] {
        let config = Config::template_for(&parse_version(release).unwrap()).unwrap();
        assert_eq!(config.q_size.get(), Some(&queue));
        assert_eq!(config.db_max_size.get(), Some(&database));
        assert_eq!(config.subj_cache_size.get(), Some(&subject));
    }
    assert!(Config::template_for(&Version::Unknown).is_none());
}
