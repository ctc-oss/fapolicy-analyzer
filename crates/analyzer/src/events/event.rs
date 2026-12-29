/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::fmt::{self, Display};
use std::str::FromStr;

use chrono::{DateTime, Utc};

use super::parse;

/// One observation, before any expansion into user or group perspectives.
/// The two ordered field lists retain unknown keys and both trust values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub subject: Vec<(String, String)>,
    pub object: Vec<(String, String)>,
    /// Absolute time when the source supplies the timezone.
    pub when: Option<DateTime<Utc>>,
    /// Original timestamp (including ambiguous locale dates).
    pub timestamp: Option<String>,
    /// Original input text or linked audit records. Empty for synthetic events.
    pub raw: String,
    pub policy_identity: Option<String>,
    pub permissive: Option<bool>,
}

impl Event {
    /// Decision metadata is allowed on either side of the log separator.
    pub fn field(&self, key: &str) -> Option<&str> {
        lookup(&self.subject, key).or_else(|| match key {
            "rule" | "dec" | "perm" => self.object_field(key),
            _ => None,
        })
    }

    pub fn object_field(&self, key: &str) -> Option<&str> {
        lookup(&self.object, key)
    }

    pub fn raw_field(&self, key: &str) -> Option<&str> {
        parse::raw_field(&self.raw, key, false)
    }

    pub fn raw_object_field(&self, key: &str) -> Option<&str> {
        parse::raw_field(&self.raw, key, true)
    }

    pub fn exe(&self) -> Option<&str> {
        self.field("exe").filter(available)
    }

    pub fn path(&self) -> Option<&str> {
        self.object_field("path").filter(available)
    }

    pub fn rule_id(&self) -> Option<u32> {
        self.field("rule")?.parse().ok()
    }

    pub fn uids(&self) -> Vec<u32> {
        self.ids("uid").collect()
    }

    pub fn gids(&self) -> Vec<u32> {
        self.ids("gid").collect()
    }

    // The unset sentinel is evidence, not a user or group to select.
    fn ids<'a>(&'a self, key: &str) -> impl Iterator<Item = u32> + 'a {
        self.field(key)
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter_map(|s| s.parse().ok())
            .filter(|&n| n != u32::MAX)
    }
}

fn available(value: &&str) -> bool {
    !matches!(*value, "" | "?" | "??")
}

fn lookup<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, value)| value.as_str())
}

impl FromStr for Event {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse::record(s, parse::message(s), &mut false)?
            .ok_or_else(|| "Not a fapolicyd event".into())
    }
}

impl Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.raw.is_empty() {
            return f.write_str(&self.raw);
        }
        for (i, fields) in [&self.subject, &self.object].iter().enumerate() {
            if i == 1 && !fields.is_empty() {
                f.write_str(" : ")?;
            }
            for (n, (key, value)) in fields.iter().enumerate() {
                if n != 0 {
                    f.write_str(" ")?;
                }
                write!(f, "{key}={value}")?;
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub enum Perspective {
    User(u32),
    Group(u32),
    Subject(String),
    All,
}

impl Perspective {
    pub fn fit(&self, e: &Event) -> bool {
        match self {
            Perspective::User(uid) => e.ids("uid").any(|id| id == *uid),
            Perspective::Group(gid) => e.ids("gid").any(|id| id == *gid),
            Perspective::Subject(subj) => e.exe() == Some(subj.as_str()),
            Perspective::All => true,
        }
    }
}
