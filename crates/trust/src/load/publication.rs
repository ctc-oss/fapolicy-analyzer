/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

/// Fields published by fapolicyd in `trust.meta` under the key `current`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publication {
    pub generation: u64,
    pub name: String,
    pub entries: Option<u64>,
    pub publish_time: Option<i64>,
    /// Preserve fields from newer daemons even when the analyzer does not use them.
    pub raw: String,
}

impl Publication {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        // Match fapolicyd's BUFFER_SIZE and TRUST_DB_GENERATION_NAME_SIZE.
        if bytes.len() >= 4096 || bytes.contains(&0) {
            return Err("invalid metadata size or embedded NUL");
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8")?;
        let mut generation = None;
        let mut name = None;
        let mut entries = None;
        let mut publish_time = None;
        for line in text.lines() {
            match line.split_once('=') {
                Some(("generation", value)) if generation.is_none() => {
                    generation = Some(value.parse().map_err(|_| "invalid generation")?);
                }
                Some(("name", value)) if name.is_none() => {
                    if value.trim().is_empty() || value.len() >= 64 || value == "trust.meta" {
                        return Err("invalid trust database name");
                    }
                    name = Some(value.to_owned());
                }
                Some(("entries", value)) if entries.is_none() => {
                    entries = Some(value.parse().map_err(|_| "invalid entry count")?);
                }
                Some(("publish_time", value)) if publish_time.is_none() => {
                    publish_time = Some(value.parse().map_err(|_| "invalid publication time")?);
                }
                Some(("generation" | "name" | "entries" | "publish_time", _)) => {
                    return Err("duplicate publication field");
                }
                // Newer daemons also publish page sizing and allocation details.
                _ => {}
            }
        }
        Ok(Self {
            generation: generation.ok_or("missing generation")?,
            name: name.ok_or("missing trust database name")?,
            entries,
            publish_time,
            raw: text.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_and_optional_fields() {
        let minimal = "name=trust.slot_1\ngeneration=3";
        let mut expected = Publication {
            generation: 3,
            name: "trust.slot_1".into(),
            entries: None,
            publish_time: None,
            raw: minimal.to_owned(),
        };
        assert_eq!(Publication::parse(minimal.as_bytes()).unwrap(), expected);
        expected.entries = Some(50);
        expected.publish_time = Some(1781000000);
        let extended = "generation=3\nname=trust.slot_1\nentries=50\npublish_time=1781000000\npage_size=4096\nmap_pages=200\n";
        expected.raw = extended.to_owned();
        assert_eq!(Publication::parse(extended.as_bytes()).unwrap(), expected);
    }

    #[test]
    fn invalid_publications() {
        let invalid: &[&[u8]] = &[
            b"",
            b"name=trust.slot_1",
            b"generation=1",
            b"generation=1\nname=",
            b"generation=-1\nname=trust.slot_1",
            b"generation=1junk\nname=trust.slot_1",
            b"generation=1\nname=trust.meta",
            b"generation=1\nname=trust.slot_1\0",
            b"generation=1\nname=\xff",
            b"generation=1\nname=trust.slot_1\nname=trust.db",
            b"generation=1\nname=trust.slot_1\nentries=-1",
            b"generation=1\nname=trust.slot_1\npublish_time=bad",
        ];
        for bytes in invalid {
            assert!(Publication::parse(bytes).is_err(), "{bytes:?}");
        }
        let long_name = format!("generation=1\nname={}", "x".repeat(64));
        assert!(Publication::parse(long_name.as_bytes()).is_err());
        let oversized = format!("generation=1\nname=trust.slot_1\n{}", "x".repeat(4096));
        assert!(Publication::parse(oversized.as_bytes()).is_err());
    }
}
