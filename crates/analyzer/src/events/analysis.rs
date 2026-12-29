/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

#[derive(Clone, Debug)]
pub struct Analysis {
    pub event: Event,
    pub subject: SubjAnalysis,
    pub object: ObjAnalysis,
}
#[derive(Clone, Debug)]
pub struct SubjAnalysis {
    pub file: String,
    pub trust: String,
    pub status: String,
    pub access: String,
}
#[derive(Clone, Debug)]
pub struct ObjAnalysis {
    pub file: String,
    pub trust: String,
    pub status: String,
    pub access: String,
    pub perm: String,
}
use std::collections::HashMap;

use super::{
    db::DB as EventDB,
    event::{Event, Perspective},
};
use fapolicy_trust::{db::DB as TrustDB, stat::Status};

/// An access code describes the logged outcome, not the action eventually
/// taken by the kernel (in particular when the daemon was permissive).
fn access(event: &Event) -> &'static str {
    match event.field("dec") {
        Some("allow" | "allow_log" | "allow_audit" | "allow_syslog") => "A",
        Some("deny" | "deny_log" | "deny_audit" | "deny_syslog") => "D",
        Some("no-opinion") => "F",
        _ => "?",
    }
}

/// Current inventory is independent of the two logged trust fields.
fn inventory(path: Option<&str>, db: &TrustDB) -> (&'static str, &'static str) {
    let Some(path) = path.filter(|p| p.starts_with('/')) else {
        return ("?", "?");
    };
    let Some(r) = db.get(path) else {
        return ("U", "U");
    };
    let source = if r.is_system() {
        "ST"
    } else if r.is_ancillary() {
        "AT"
    } else {
        "?"
    };
    let status = match &r.status {
        Some(Status::Trusted(..)) => "T",
        Some(Status::Discrepancy(..)) => "D",
        Some(Status::Missing(..)) => "U",
        None => "?",
    };
    (source, status)
}

pub fn analyze(db: &EventDB, from: Perspective, trust: &TrustDB) -> Vec<Analysis> {
    analyze_filtered(db, from, trust, |_| true)
}

/// Apply the time window before computing aggregate subject outcomes.
pub fn analyze_filtered(
    db: &EventDB,
    from: Perspective,
    trust: &TrustDB,
    include: impl Fn(&Event) -> bool,
) -> Vec<Analysis> {
    let events = db.iter().filter(|e| include(e) && from.fit(e));
    let mut outcomes = HashMap::new();
    for e in events.clone() {
        if let Some(exe) = e.exe() {
            let code = access(e);
            outcomes
                .entry(exe)
                .and_modify(|old| {
                    if *old != code {
                        *old = if matches!(*old, "?" | "F") || matches!(code, "?" | "F") {
                            "?"
                        } else {
                            "P"
                        };
                    }
                })
                .or_insert(code);
        }
    }
    events
        .map(|e| {
            let (source, status) = inventory(e.exe(), trust);
            let (obj_source, obj_status) = inventory(e.path(), trust);
            Analysis {
                event: e.clone(),
                subject: SubjAnalysis {
                    file: e.exe().unwrap_or_default().into(),
                    trust: source.into(),
                    status: status.into(),
                    access: e
                        .exe()
                        .and_then(|s| outcomes.get(s).copied())
                        .unwrap_or_else(|| access(e))
                        .into(),
                },
                object: ObjAnalysis {
                    file: e.path().unwrap_or_default().into(),
                    trust: obj_source.into(),
                    status: obj_status.into(),
                    access: access(e).into(),
                    perm: e.field("perm").unwrap_or("?").into(),
                },
            }
        })
        .collect()
}
