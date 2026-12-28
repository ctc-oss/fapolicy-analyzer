/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_daemon::conf::{ops::Changeset, with_error_message, Severity, ValidationTarget, DB};
use fapolicy_daemon::fapolicyd::Version;
use fapolicy_daemon::Config;

fn parse(text: &str) -> DB {
    Changeset::default().set(text).unwrap().clone()
}

#[test]
fn decimal_values_must_fit_the_daemon() {
    assert!(!parse(&format!("q_size = {}", "9".repeat(100))).is_valid());
    for value in ["4294967296", "123junk", "-1", "+1"] {
        assert!(!parse(&format!("q_size = {value}")).is_valid());
    }
    assert!(parse("q_size = 4294967295").is_valid());
    assert!(!parse("nice_val = 21").is_valid());
    assert!(parse("nice_val = 20").is_valid());
}

#[test]
fn repeated_keys_are_not_silently_overwritten() {
    let text = "# header\nq_size = 99\n\nq_size = 100\n";
    let db = parse(text);
    assert_eq!(db.text(), text);
    assert!(!db.is_valid());
    assert!(with_error_message(text).unwrap_err().contains("Line 4"));
}

#[test]
fn invalid_content_reaches_the_text_error_check() {
    let text = "# header\npermissive = bad";
    assert!(!parse(text).is_valid());
    assert!(with_error_message(text).unwrap_err().contains("Line 2"));
}

#[test]
fn draft_assignments_need_spaces_before_deployment() {
    let target = ValidationTarget::default();
    for text in [
        "permissive=0\n",
        "permissive =1\n",
        "permissive\t=\t1\n",
        "permissive = 0\r\n",
    ] {
        let db = parse(text);
        assert!(db.is_valid());
        assert_eq!(
            db.publication_error(target).unwrap().severity,
            Severity::DraftOnly
        );
    }
    assert!(parse("  permissive  =   1  \n")
        .publication_error(target)
        .is_none());
    assert!(!parse("permissive = 0\0").is_valid());
}

#[test]
fn line_length_and_final_newline_depend_on_target() {
    let draft = parse("permissive = 1");
    assert!(draft.is_valid());
    assert_eq!(
        draft
            .publication_error(Default::default())
            .unwrap()
            .severity,
        Severity::DraftOnly
    );
    for (minor, max) in [(4, 158), (5, 8190)] {
        let target = ValidationTarget {
            version: &Version::Release {
                major: 1,
                minor,
                patch: 0,
            },
            ..Default::default()
        };
        for (size, rejected) in [(max, false), (max + 1, true)] {
            let text = format!("{:size$}\n", "permissive = 1");
            assert_eq!(text.len(), size + 1);
            let db = parse(&text);
            assert_eq!(db.text(), text);
            assert_eq!(db.publication_error(target).is_some(), rejected);
        }
        assert!(parse("permissive = 1").publication_error(target).is_none());
    }
    let legacy = ValidationTarget {
        version: &Version::Release {
            major: 1,
            minor: 3,
            patch: 7,
        },
        ..Default::default()
    };
    assert!(parse("permissive = 1").first_error(legacy).is_some());
    assert!(parse("permissive = 1\n").first_error(legacy).is_none());
}

#[test]
fn large_caches_and_reset_values_are_warnings() {
    let target = ValidationTarget {
        version: &Version::Release {
            major: 2,
            minor: 0,
            patch: 3,
        },
        rpm: Some(true),
        filesystem_mark: Some(true),
        ..Default::default()
    };
    for (name, bound) in [
        ("q_size", 10480),
        ("subj_cache_size", 16384),
        ("obj_cache_size", 32768),
    ] {
        assert!(parse(&format!("{name} = {bound}"))
            .diagnostics(target)
            .iter()
            .all(|d| d.severity == Severity::Info));
        let db = parse(&format!("{name} = {}", bound + 1));
        assert_eq!(db.diagnostics(target)[0].severity, Severity::Warning);
        assert!(db.publication_error(target).is_none());
    }
    let text = "permissive = 2\nrpm_sha256_only = 3\nallow_filesystem_mark = 4\n";
    let db = parse(text);
    let cfg = Config::from(&db);
    assert_eq!(db.text(), text);
    assert_eq!(cfg.permissive.get(), Some(&true));
    assert_eq!(cfg.rpm_sha256_only.get(), Some(&false));
    assert_eq!(cfg.allow_filesystem_mark.get(), Some(&false));
    assert!(db.publication_error(target).is_none());
    let messages = db.diagnostics(target);
    assert_eq!(messages.len(), 3);
    for (index, item) in messages.iter().enumerate() {
        assert_eq!(item.line, index + 1);
        assert_eq!(item.severity, Severity::Warning);
        assert!(item.message.ends_with(if index == 0 { "1" } else { "0" }));
    }
    let unsupported = ValidationTarget {
        rpm: Some(false),
        filesystem_mark: Some(false),
        ..target
    };
    assert!(db.diagnostics(unsupported)[1..]
        .iter()
        .all(|d| d.message.contains("ignored")));
    let ignored = parse("rpm_sha256_only = ignored\nallow_filesystem_mark = ignored\n");
    assert!(ignored.first_error(target).is_some());
    assert!(ignored.publication_error(unsupported).is_none());
    assert_eq!(ignored.diagnostics(unsupported).len(), 2);
}

#[test]
fn ignored_mounts_preserve_drafts_and_require_absolute_paths() {
    use fapolicy_daemon::conf::{config::ConfigToken::IgnoreMounts, Line};
    let target = ValidationTarget {
        version: &Version::Release {
            major: 1,
            minor: 4,
            patch: 0,
        },
        ..Default::default()
    };
    let text = "ignore_mounts = /mnt/a, /mnt/b\n";
    let db = parse(text);
    assert_eq!(db.text(), text);
    assert!(db.first_error(target).is_none());
    assert_eq!(
        db.publication_error(target).unwrap().severity,
        Severity::DraftOnly
    );
    assert_eq!(
        db.iter().next().unwrap().to_string(),
        "ignore_mounts = /mnt/a,/mnt/b"
    );
    let cfg = Config::from(&db);
    assert_eq!(cfg.ignore_mounts.get().unwrap(), &["/mnt/a", "/mnt/b"]);
    for bad in ["", "relative", "/mnt/a,relative"] {
        let db = parse(&format!("ignore_mounts = {bad}\n"));
        assert!(db.first_error(target).unwrap().message.contains("absolute"));
        assert!(Config::from(&db).ignore_mounts.get().is_none());
    }
    let db = DB::from(vec![Line::Valid(IgnoreMounts(vec!["relative".into()]))]);
    assert!(db.first_error(target).is_some());
}

#[test]
fn ignored_mounts_follow_the_target_and_effective_mark_setting() {
    let target = ValidationTarget {
        version: &Version::Release {
            major: 1,
            minor: 4,
            patch: 0,
        },
        filesystem_mark: Some(true),
        ..Default::default()
    };
    let mounts = "ignore_mounts = /mnt/a,/mnt/b\n";
    let db = parse(mounts);
    assert!(db.publication_error(target).is_none());
    assert!(db
        .first_error(ValidationTarget {
            version: &Version::Release {
                major: 1,
                minor: 3,
                patch: 7
            },
            ..target
        })
        .unwrap()
        .message
        .contains("1.4.0"));
    assert_eq!(
        db.publication_error(Default::default()).unwrap().severity,
        Severity::DraftOnly
    );
    let marks = "allow_filesystem_mark = 1\n";
    for text in [format!("{marks}{mounts}"), format!("{mounts}{marks}")] {
        let db = parse(&text);
        let error = db.first_error(target).unwrap();
        assert!(error.message.contains("allow_filesystem_mark"));
        assert!(db
            .publication_error(ValidationTarget {
                filesystem_mark: Some(false),
                ..target
            })
            .is_none());
    }
    for n in [0, 2] {
        assert!(parse(&format!("allow_filesystem_mark = {n}\n{mounts}"))
            .publication_error(target)
            .is_none());
    }
    for inactive in [
        "# ignore_mounts = /mnt/a",
        "ignore_mounts = /",
        "ignore_mounts = ,,,",
    ] {
        assert!(parse(&format!("{marks}{inactive}\n"))
            .publication_error(target)
            .is_none());
    }
}

#[test]
fn worker_checks_use_target_limits_and_complete_input() {
    use fapolicy_daemon::conf::WorkerLimits;
    let limits = WorkerLimits {
        online_cpus: Some(32),
        max_open_files: Some(65536),
        memory_budget: Some(1 << 30),
    };
    let check = |text: &str, workers| {
        parse(text).publication_error(ValidationTarget {
            version: &Version::Release {
                major: 2,
                minor: 0,
                patch: 3,
            },
            workers: Some(workers),
            ..Default::default()
        })
    };
    let four = "# four workers\ndecision_threads = 4\n";
    assert!(check("decision_threads = 32\n", limits).is_none());
    let error = check(
        four,
        WorkerLimits {
            online_cpus: Some(2),
            ..limits
        },
    )
    .unwrap();
    assert_eq!(error.line, 2);
    assert!(error.message.contains("CPU count of 2"));
    assert!(check(
        four,
        WorkerLimits {
            online_cpus: None,
            ..limits
        }
    )
    .is_some());
    assert!(check(
        four,
        WorkerLimits {
            max_open_files: None,
            ..limits
        }
    )
    .is_some());

    let floor = WorkerLimits {
        max_open_files: Some(1024),
        ..limits
    };
    assert!(check(&format!("{four}q_size = 4080\n"), floor).is_none());
    assert!(check(&format!("q_size = 4081\n{four}"), floor)
        .unwrap()
        .message
        .contains("16388 file descriptors"));
    assert!(check("q_size = 16321\n", floor).is_some()); // implicit single worker

    let implicit = check("subj_cache_size = 4099\nq_size = 20000\n", floor).unwrap();
    assert_eq!(implicit.line, 2);
    assert!(check(
        "permissive = 0\n",
        WorkerLimits {
            memory_budget: Some(0),
            ..limits
        }
    )
    .is_none());

    // Measured with worker_memory_estimate in daemon-config.c (2.0–2.0.3).
    if cfg!(all(target_pointer_width = "64", target_env = "gnu")) {
        assert!(check(
            "permissive = 0\n",
            WorkerLimits {
                memory_budget: Some(570247),
                ..limits
            }
        )
        .is_some());
        let text = format!("{four}q_size = 824\n");
        assert!(check(
            &text,
            WorkerLimits {
                memory_budget: Some(2_285_600),
                ..limits
            }
        )
        .is_none());
        let error = check(
            &text,
            WorkerLimits {
                memory_budget: Some(2_285_599),
                ..limits
            },
        )
        .unwrap();
        assert!(error.message.contains("2285600 bytes"));
        let largest = "decision_threads = 32\nq_size = 4294967295\nsubj_cache_size = 4294967295\nobj_cache_size = 4294967295\n";
        assert!(check(
            largest,
            WorkerLimits {
                max_open_files: Some(u64::MAX),
                ..limits
            }
        )
        .unwrap()
        .message
        .contains("18382460554112 bytes"));
    }
}

#[test]
fn implicit_worker_sizes_have_offline_guidance() {
    let notes = parse("q_size = 800\n").diagnostics(ValidationTarget {
        version: &Version::Release {
            major: 2,
            minor: 0,
            patch: 0,
        },
        ..Default::default()
    });
    assert!(notes.iter().any(|d| d.message.contains("Per worker")));
    assert!(notes
        .iter()
        .any(|d| d.message.contains("limits are unknown")));
    assert!(notes.iter().all(|d| d.severity == Severity::Info));
}

#[cfg(target_pointer_width = "64")]
#[test]
fn constructed_tokens_cannot_bypass_numeric_bounds() {
    use fapolicy_daemon::conf::{
        config::{ConfigToken::*, DatabaseSize},
        Line,
    };
    for token in [
        QSize(usize::MAX),
        SubjCacheSize(usize::MAX),
        ObjCacheSize(usize::MAX),
        DoStatReport(usize::MAX),
        DetailedReport(usize::MAX),
        ReportInterval(usize::MAX),
        DbMaxSize(DatabaseSize::FixedMiB(usize::MAX)),
    ] {
        let db = DB::from(vec![Line::Valid(token)]);
        assert!(db.first_error(ValidationTarget::default()).is_some());
    }
}

#[test]
fn constructed_names_must_pass_the_same_checks_as_text() {
    use fapolicy_daemon::conf::{config::ConfigToken::*, Line};
    for token in [
        UID("4294967296".into()),
        GID("22bad".into()),
        WatchFs(vec!["/invalid".into()]),
        WatchFs(vec![]),
        Trust(vec![]),
    ] {
        let db = DB::from(vec![Line::Valid(token)]);
        assert!(!db.is_valid());
        assert!(db.publication_error(ValidationTarget::default()).is_some());
    }
}

#[test]
fn credentials_apply_in_file_order_without_host_lookups() {
    let target = ValidationTarget::default();
    for (text, group, overwritten) in [
        ("uid = 9\ngid = 7\n", Some("7"), false),
        ("gid = 7\nuid = 9\n", Some("9"), true),
        ("gid = 7\nuid = offline-user\n", None, true),
        (
            "uid = offline-user\ngid = group_name\n",
            Some("group_name"),
            false,
        ),
        ("uid = 4294967295\n", Some("4294967295"), false),
    ] {
        let db = parse(text);
        assert_eq!(db.text(), text);
        assert!(db.publication_error(target).is_none());
        let config = Config::from(&db);
        assert_eq!(config.gid.get().map(String::as_str), group);
        assert_eq!(
            db.diagnostics(target).iter().any(|d| d.line == 2
                && d.severity == Severity::Warning
                && d.message.contains("overrides")),
            overwritten
        );
    }
    for name in ["uid", "gid"] {
        for bad in ["", "4294967296", "+1", "-1", "22bad", "two words", "=9"] {
            let text = format!("{name} = {bad}\n");
            assert!(!parse(&text).is_valid(), "{text}");
        }
        assert!(parse(&format!("{name} = 4294967295\n")).is_valid());
    }
}

#[test]
fn filesystem_names_and_trust_backends_round_trip() {
    use fapolicy_daemon::conf::config::TrustBackend;
    let text = "watch_fs = ext4,iso9660,trace-fs,fuse.sshfs,fs_name\ntrust = debdb,file,rpmdb\n";
    let db = parse(text);
    assert!(db.is_valid());
    assert_eq!(db.text(), text);
    let config = Config::from(&db);
    assert_eq!(
        config.watch_fs.get().unwrap(),
        &["ext4", "iso9660", "trace-fs", "fuse.sshfs", "fs_name"]
    );
    assert_eq!(
        config.trust.get().unwrap(),
        &[TrustBackend::Deb, TrustBackend::File, TrustBackend::Rpm]
    );
    assert_eq!(
        db.iter().last().unwrap().to_string(),
        "trust = debdb,file,rpmdb"
    );
    for bad in [
        "watch_fs = ,",
        "watch_fs = ext4, xfs",
        "trust = deb,file",
        "trust = rpm",
        "trust = unknown",
        "trust = ,",
    ] {
        assert!(!parse(bad).is_valid(), "{bad}");
    }
    assert!(parse("trust = file\nwatch_fs = ,ext4,,tmpfs,\n").is_valid());
}

#[test]
fn integrity_modes_are_case_insensitive_but_source_text_survives() {
    use fapolicy_daemon::conf::config::IntegritySource;
    for (value, mode) in [
        ("none", IntegritySource::None),
        ("Size", IntegritySource::Size),
        ("iMa", IntegritySource::Ima),
        ("SHA256", IntegritySource::Sha256),
    ] {
        let text = format!("integrity = {value}\n");
        let db = parse(&text);
        assert_eq!(db.text(), text);
        assert_eq!(Config::from(&db).integrity.get(), Some(&mode));
        assert_eq!(mode.to_string(), value.to_ascii_lowercase());
    }
    for bad in ["hash", "sha512", ""] {
        let text = format!("integrity = {bad}\n");
        assert!(with_error_message(&text).unwrap_err().contains("sha256"));
        assert_eq!(parse(&text).text(), text);
    }
}

#[test]
fn unavailable_features_block_publication_but_preserve_the_draft() {
    for enabled in [None, Some(true), Some(false)] {
        let target = ValidationTarget {
            rpm: enabled,
            deb: enabled,
            ima: enabled,
            ..Default::default()
        };
        for value in [
            "trust = debdb,file\n",
            "trust = rpmdb,file\n",
            "integrity = ima\n",
        ] {
            let db = parse(value);
            assert!(db.first_error(target).is_none());
            assert_eq!(
                db.publication_error(target).is_some(),
                enabled == Some(false)
            );
        }
        assert!(parse("trust = file\n").publication_error(target).is_none());
    }
}

#[test]
fn syslog_format_preserves_accepted_layouts_and_checks_each_side() {
    for fields in [
        "rule,dec,perm,auid,pid,exe,:,path,ftype,trust",
        "auid,uid,sessionid,pid,ppid,trust,gid,comm,exe,:,trust,dir,device,sha256hash",
        "perm,dec,:,rule,path",
        "uid,,,:,path,",
        "uid,:,:,path",
        ":",
    ] {
        let text = format!("syslog_format = {fields}\n");
        let db = parse(&text);
        assert_eq!(db.text(), text);
        assert!(db.diagnostics(Default::default()).is_empty(), "{fields}");
        assert_eq!(
            *Config::from(&db).syslog_format.get().unwrap(),
            fields
                .split(',')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        );
    }
    for (fields, reason) in [
        ("rule,dec,uid", "':'"),
        ("uid:path", "subject"),
        ("path,:,path", "subject"),
        ("pattern,:,path", "subject"),
        ("all,:,path", "subject"),
        ("dir,:,dir", "subject"),
        ("ftype,:,ftype", "subject"),
        ("uid,:,exe", "object"),
        ("uid,:,all", "object"),
        ("uid,:,nonsense", "nonsense"),
    ] {
        let text = format!("# log\nsyslog_format = {fields}\n");
        let db = parse(&text);
        let error = db.publication_error(Default::default()).unwrap();
        assert_eq!(error.line, 2);
        assert_eq!(error.severity, Severity::Error);
        assert!(error.message.contains(reason), "{}", error.message);
        assert!(Config::from(&db).syslog_format.get().is_none());
        assert_eq!(db.text(), text);
    }
}

#[test]
fn syslog_format_uses_the_target_object_fields() {
    use fapolicy_daemon::version::parse_version;
    let current = parse("syslog_format = uid,:,filehash\n");
    let mode = parse("syslog_format = uid,:,mode\n");
    let alias = parse("syslog_format = uid,:,sha256hash\n");
    for db in [&current, &mode] {
        assert!(db.is_valid());
        assert_eq!(
            db.publication_error(Default::default()).unwrap().severity,
            Severity::DraftOnly
        );
    }
    for (release, filehash_ok, mode_ok) in [
        ("1.4.1", false, true),
        ("1.4.2", true, true),
        ("1.4.5", true, true),
        ("1.5", true, false),
        ("2.0.3", true, false),
    ] {
        let target = ValidationTarget {
            version: &parse_version(release).unwrap(),
            ..Default::default()
        };
        assert_eq!(current.first_error(target).is_none(), filehash_ok);
        assert_eq!(mode.first_error(target).is_none(), mode_ok);
        assert!(alias.publication_error(target).is_none());
    }
}

#[test]
fn syslog_format_warns_about_ignored_fields_without_validating_them() {
    let prefix = format!("syslog_format = {}:,", "uid,".repeat(19));
    assert!(!parse(&format!("{prefix}bad\n")).is_valid());
    let exact = parse(&format!("{prefix}path\n"));
    assert!(exact.diagnostics(Default::default()).is_empty());
    let text = format!("{prefix}path,bad,mode,filehash\n");
    let db = parse(&text);
    assert!(db.publication_error(Default::default()).is_none());
    let diagnostics = db.diagnostics(Default::default());
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, Severity::Warning);
    assert!(diagnostics[0].message.contains("21"));
    assert_eq!(db.text(), text);
}
