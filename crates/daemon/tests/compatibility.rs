/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

mod fixtures;

use fixtures::{load, Fixture};

fn check_settings(data: &Fixture) -> Result<(), String> {
    let mut lines = data.config.lines().filter(|line| {
        let text = line.trim_start();
        !text.is_empty() && !text.starts_with('#')
    });
    for (key, value) in &data.expected_settings {
        let expected = format!("{key} = {value}");
        let actual = lines.next();
        if actual != Some(expected.as_str()) {
            return Err(format!(
                "{}/fapolicyd.conf expected {expected:?}, found {actual:?}",
                data.tag
            ));
        }
    }
    if let Some(extra) = lines.next() {
        return Err(format!("{}/fapolicyd.conf unexpected {extra:?}", data.tag));
    }
    Ok(())
}

#[test]
fn tagged_inputs_match_manifest() -> Result<(), String> {
    for (tag, count) in [("v1.3", 16), ("v1.5", 19), ("v1.6", 19), ("v2.0.3", 20)] {
        let data = load(tag);
        assert_eq!(data.expected_settings.len(), count, "{tag}/manifest.tsv");
        check_settings(&data)?;
        let expected = [
            (
                "2-specific.rules",
                "allow perm=execute all : path=/opt/example/tool\n",
            ),
            ("10-default.rules", "deny perm=execute all : all\n"),
        ];
        let actual: Vec<_> = data
            .rules
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_str()))
            .collect();
        assert_eq!(actual, expected, "{tag}/rules.d");
    }
    Ok(())
}

#[test]
fn corruption_identifies_release_and_file() {
    let mut data = load("v1.6");
    data.config = data
        .config
        .replace("db_max_size = auto", "db_max_size = 100");
    let error = check_settings(&data).unwrap_err();
    assert!(error.contains("v1.6/fapolicyd.conf"));
    assert!(error.contains("db_max_size"));
}

#[test]
fn shipped_settings_are_valid_and_round_trip_on_their_own_release() {
    use fapolicy_daemon::conf::{with_target, ValidationTarget};
    use fapolicy_daemon::version::parse_version;
    for tag in ["v1.3", "v1.5", "v1.6", "v2.0.3"] {
        let data = load(tag);
        let version = parse_version(&tag[1..]).unwrap();
        let target = ValidationTarget {
            version: &version,
            ..Default::default()
        };
        let db = with_target(&data.config, target).unwrap_or_else(|e| panic!("{tag}: {e}"));
        assert_eq!(db.text(), data.config);
        assert!(db.publication_error(target).is_none());
    }
}
