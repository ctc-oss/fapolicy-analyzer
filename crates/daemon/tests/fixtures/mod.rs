/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Tagged daemon inputs for integration tests. Keep these independent of
//! production parsers so a new input can be pinned before support lands.

use std::fs;
use std::path::Path;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/compatibility");
const MANIFEST: &str = include_str!("../data/compatibility/manifest.tsv");

pub struct Fixture {
    pub tag: &'static str,
    pub config: String,
    pub expected_settings: Vec<(&'static str, &'static str)>,
    pub rules: Vec<(String, String)>,
}

pub fn load(tag: &'static str) -> Fixture {
    let mut rows = MANIFEST.lines();
    let header: Vec<_> = rows.next().unwrap().split('\t').collect();
    let column = header
        .iter()
        .position(|&name| name == tag)
        .unwrap_or_else(|| panic!("{tag}/manifest.tsv missing release column"));
    let expected_settings = rows
        .filter_map(|row| {
            let fields: Vec<_> = row.split('\t').collect();
            assert_eq!(fields.len(), header.len(), "{tag}/manifest.tsv {row}");
            (fields[column] != "-").then_some((fields[0], fields[column]))
        })
        .collect();

    let root = Path::new(ROOT);
    let config = fs::read_to_string(root.join(tag).join("fapolicyd.conf"))
        .unwrap_or_else(|err| panic!("{tag}/fapolicyd.conf {err}"));
    let mut rules = Vec::new();
    for entry in
        fs::read_dir(root.join("rules.d")).unwrap_or_else(|err| panic!("{tag}/rules.d {err}"))
    {
        let entry = entry.unwrap_or_else(|err| panic!("{tag}/rules.d {err}"));
        let name = entry.file_name().to_string_lossy().into_owned();
        let contents = fs::read_to_string(entry.path())
            .unwrap_or_else(|err| panic!("{tag}/rules.d/{name} {err}"));
        rules.push((name, contents));
    }
    // The synthetic files have distinct numeric prefixes. This is only the
    // fixture expectation, not a general implementation of version sorting.
    rules.sort_by_key(|(name, _)| {
        name.split_once('-')
            .and_then(|(n, _)| n.parse::<u32>().ok())
            .unwrap_or_else(|| panic!("{tag}/rules.d/{name} missing numeric prefix"))
    });
    Fixture {
        tag,
        config,
        expected_settings,
        rules,
    }
}
