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
    assert_matches!(x.report_interval, Entry::Missing);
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

#[test]
fn report_interval_appears_in_1_3_3_template() {
    use fapolicy_daemon::conf::{with_target, Severity, ValidationTarget};
    use fapolicy_daemon::version::parse_version;
    let target = |version| ValidationTarget {
        version,
        ..Default::default()
    };
    let v13 = parse_version("1.3").unwrap();
    let before = parse_version("1.3.2").unwrap();
    let after = parse_version("1.3.3").unwrap();
    assert_matches!(
        Config::template_for(&before).unwrap().report_interval,
        Entry::Missing
    );
    assert_eq!(
        Config::template_for(&after).unwrap().report_interval.get(),
        Some(&0)
    );
    let original = include_str!("data/compatibility/v1.3/fapolicyd.conf");
    let legacy = with_target(original, target(&v13)).unwrap();
    assert_matches!(Config::from(&legacy).report_interval, Entry::Missing);
    assert_eq!(legacy.text(), original);
    assert!(with_target("do_stat_report = 2\n", target(&v13)).is_ok());

    // v1.3.3 added one line to the template shipped with v1.3.2.
    let template = concat!(include_str!("data/default.conf"), "report_interval = 0\n");
    let db = with_target(template, target(&after)).unwrap();
    assert_eq!(Config::from(&db).report_interval.get(), Some(&0));
    assert!(db.publication_error(target(&after)).is_none());
    let old = db.publication_error(target(&before)).unwrap();
    assert_eq!(old.severity, Severity::Error);
    assert!(old.message.contains("report_interval"));
    assert_eq!(
        db.publication_error(Default::default()).unwrap().severity,
        Severity::DraftOnly
    );
}

#[test]
fn report_settings_preserve_unsigned_values() {
    use fapolicy_daemon::conf::{with_target, Severity, ValidationTarget};
    use fapolicy_daemon::fapolicyd::Version;
    let target = ValidationTarget {
        version: &Version::Release {
            major: 2,
            minor: 0,
            patch: 3,
        },
        ..Default::default()
    };
    for n in [0, 1, 2, 3, u32::MAX as usize] {
        let text = format!("report_interval = 60\ndo_stat_report = {n}\ndetailed_report = {n}\n");
        let db = with_target(&text, target).unwrap();
        assert!(db.publication_error(target).is_none());
        assert_eq!(db.text(), text);
        let cfg = Config::from(&db);
        assert_eq!(cfg.do_stat_report.get(), Some(&n));
        assert_eq!(cfg.detailed_report.get(), Some(&n));
        assert_eq!(cfg.report_interval.get(), Some(&60));
        let messages = db.diagnostics(target);
        if n <= 1 {
            assert!(messages.is_empty());
        } else {
            assert_eq!(messages.len(), 2);
            assert!(messages.iter().all(|m| m.severity == Severity::Warning));
            assert_eq!(messages[0].line, 2);
            assert_eq!(messages[0].message.contains("reset to 1"), n > 2);
            assert!(messages[1].message.contains("treated as enabled"));
        }
    }
}

#[test]
fn invalid_report_numbers_remain_visible() {
    use fapolicy_daemon::conf::ops::Changeset;
    for raw in ["-1", "+1", "1s", "4294967296"] {
        let text =
            format!("report_interval = {raw}\ndo_stat_report = {raw}\ndetailed_report = {raw}\n");
        let mut draft = Changeset::default();
        let db = draft.set(&text).unwrap();
        assert!(!db.is_valid());
        assert_eq!(db.text(), text);
        let cfg = Config::from(db);
        for entry in [cfg.report_interval, cfg.do_stat_report, cfg.detailed_report] {
            assert_matches!(entry, Entry::Invalid(value) if value == raw);
        }
    }
}

#[test]
fn metrics_modes_are_checked_against_the_selected_version() {
    use fapolicy_daemon::conf::{ops::Changeset, Severity, ValidationTarget};
    use fapolicy_daemon::version::parse_version;

    let legacy = parse_version("1.4.5").unwrap();
    let supported = parse_version("1.5").unwrap();
    let defaults = Config::template_for(&supported).unwrap();
    assert_eq!(defaults.reset_strategy.get().unwrap().to_string(), "never");
    assert_eq!(defaults.timing_collection.get().unwrap().to_string(), "off");
    let prior = Config::template_for(&parse_version("1.4.5").unwrap()).unwrap();
    assert!(prior.reset_strategy.get().is_none());
    assert!(prior.timing_collection.get().is_none());
    let mut changes = Changeset::default();
    for text in ["reset_strategy = never\n", "timing_collection = off\n"] {
        let db = changes.set(text).unwrap();
        assert!(db.is_valid());
        assert_eq!(
            db.publication_error(ValidationTarget::default())
                .unwrap()
                .severity,
            Severity::DraftOnly
        );
        assert!(db
            .first_error(ValidationTarget {
                version: &legacy,
                ..Default::default()
            })
            .is_some());
        assert!(db
            .publication_error(ValidationTarget {
                version: &supported,
                ..Default::default()
            })
            .is_none());
    }
}

#[test]
fn metrics_modes_preserve_case_and_keep_distinct_values() {
    use fapolicy_daemon::conf::config::{ResetStrategy, TimingCollection};
    use fapolicy_daemon::conf::{ops::Changeset, ValidationTarget};
    use fapolicy_daemon::version::parse_version;

    let version = parse_version("2.0.3").unwrap();
    let mut changes = Changeset::default();
    for (reset, strategy) in [
        ("NeVeR", ResetStrategy::Never),
        ("AUTO", ResetStrategy::Auto),
        ("manual", ResetStrategy::Manual),
    ] {
        for (timing, collection) in [
            ("off", TimingCollection::Off),
            ("ManuAL", TimingCollection::Manual),
        ] {
            let text = format!("reset_strategy = {reset}\ntiming_collection = {timing}\n");
            let db = changes.set(&text).unwrap();
            let config = Config::from(db);
            assert_eq!(config.reset_strategy.get(), Some(&strategy));
            assert_eq!(config.timing_collection.get(), Some(&collection));
            assert_eq!(db.text(), text);
            assert_eq!(
                db.iter().map(ToString::to_string).collect::<Vec<_>>(),
                text.to_ascii_lowercase().lines().collect::<Vec<_>>()
            );
            assert!(db
                .diagnostics(ValidationTarget {
                    version: &version,
                    ..Default::default()
                })
                .is_empty());
        }
    }
}

#[test]
fn metrics_modes_distinguish_missing_and_invalid_settings() {
    use fapolicy_daemon::conf::ops::Changeset;
    let legacy = from_file("tests/data/compatibility/v1.3/fapolicyd.conf").unwrap();
    let config = Config::from(&legacy);
    assert_matches!(config.reset_strategy, Entry::Missing);
    assert_matches!(config.timing_collection, Entry::Missing);

    let mut changes = Changeset::default();
    let db = changes
        .set("reset_strategy = off\ntiming_collection = auto\n")
        .unwrap();
    let config = Config::from(db);
    assert_matches!(config.reset_strategy, Entry::Invalid(v) if v == "off");
    assert_matches!(config.timing_collection, Entry::Invalid(v) if v == "auto");
    let diagnostics = db.diagnostics(Default::default());
    assert!(!db.is_valid());
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics[0].message.contains("never, auto or manual"));
    assert!(diagnostics[1].message.contains("off or manual"));
}

#[test]
fn decision_workers_distinguish_missing_invalid_and_explicit_counts() {
    use fapolicy_daemon::conf::{ops::Changeset, Severity, ValidationTarget};
    use fapolicy_daemon::version::parse_version;
    let mut changes = Changeset::default();
    let old = parse_version("1.6").unwrap();
    let new = parse_version("2.0").unwrap();
    assert_matches!(
        Config::template_for(&old).unwrap().decision_threads,
        Entry::Missing
    );
    assert_eq!(
        Config::template_for(&new).unwrap().decision_threads.get(),
        Some(&1)
    );
    let db = changes.set("q_size = 800\n").unwrap();
    assert_matches!(Config::from(db).decision_threads, Entry::Missing);
    for bad in ["0", "33", "-1", "1junk", "4294967296"] {
        let text = format!("# draft\ndecision_threads = {bad}\n");
        let db = changes.set(&text).unwrap();
        assert_eq!(db.text(), text);
        assert_matches!(Config::from(db).decision_threads, Entry::Invalid(raw) if raw == bad);
        assert_eq!(db.first_error(Default::default()).unwrap().line, 2);
    }
    for n in [1, 32] {
        let text = format!("decision_threads = {n}");
        let db = changes.set(&(text.clone() + "\n")).unwrap();
        assert_eq!(db.iter().next().unwrap().to_string(), text);
        assert_eq!(Config::from(db).decision_threads.get(), Some(&n));
        assert_eq!(
            db.publication_error(Default::default()).unwrap().severity,
            Severity::DraftOnly
        );
        assert!(db
            .first_error(ValidationTarget {
                version: &old,
                ..Default::default()
            })
            .is_some());
        let target = ValidationTarget {
            version: &new,
            ..Default::default()
        };
        assert!(db.publication_error(target).is_none());
        let notes = db.diagnostics(target);
        assert!(notes.iter().any(|d| d.message.contains("unknown")));
        assert!(notes
            .iter()
            .any(|d| d.message.contains(&format!("{} of 40 LMDB", n + 8))));
    }
}
