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
    };
    for (name, bound) in [
        ("q_size", 10480),
        ("subj_cache_size", 16384),
        ("obj_cache_size", 32768),
    ] {
        assert!(parse(&format!("{name} = {bound}"))
            .diagnostics(target)
            .is_empty());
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
