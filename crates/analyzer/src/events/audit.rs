/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::error::Error;
use crate::events::event::Event;
use crate::events::read::Import;
use chrono::DateTime;
use fapolicy_auparse::audit::{self, Parser, Record};
use fapolicy_auparse::record::Type;
use std::path::Path;

pub fn events(path: Option<String>) -> Result<Vec<Event>, Error> {
    Ok(import(path)?.events)
}

/// Count decisions individually. Ignore unrelated linked audit events as a unit.
pub fn import(path: Option<String>) -> Result<Import, Error> {
    let mut cursor = match path {
        Some(path) => audit::file(Path::new(&path)),
        None => audit::logs(),
    }?;
    let mut report = Import::default();
    while let Some(group) = cursor.next_matching(is_fanotify, &mut report.ignored)? {
        for record in group.records.iter().filter(|r| is_fanotify(r.kind)) {
            match decision(&group, record) {
                Ok(event) => report.events.push(event),
                Err(error) => {
                    report.rejected += 1;
                    if report.diagnostics.len() < 20 {
                        report.diagnostics.push((record.line, error.to_string()));
                    }
                }
            }
        }
    }
    Ok(report)
}

fn is_fanotify(kind: u32) -> bool {
    Type::from(kind) == Type::Fanotify
}

pub struct Parse;
impl Parser<Event> for Parse {
    type Error = Error;

    fn parse(&self, e: &audit::Event) -> Result<Event, Self::Error> {
        let record = e
            .records
            .iter()
            .find(|r| is_fanotify(r.kind))
            .ok_or_else(|| Error::MetaError("Missing FANOTIFY record".into()))?;
        decision(e, record)
    }

    fn on_error(&mut self, e: Self::Error) {
        log::warn!("audit parse error: {e:?}");
    }
}

fn decision(group: &audit::Event, fan: &Record) -> Result<Event, Error> {
    let mut event = Event {
        when: DateTime::from_timestamp(group.ts(), group.millis.saturating_mul(1_000_000)),
        timestamp: Some(format!("{}.{:03}", group.ts(), group.millis)),
        raw: group
            .records
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        ..Event::default()
    };
    let mut missing = Vec::new();
    let subject = &mut event.subject;
    subject.push(("source".into(), "audit".into()));
    subject.push(("serial".into(), group.serial.to_string()));
    for key in ["resp", "fan_type", "fan_info", "subj_trust", "obj_trust"] {
        if let Some(value) = fan.field(key) {
            subject.push((key.into(), value.into()));
        }
    }
    // The response is the kernel's observed access result. Unrecognized
    // values cannot establish an allow or denial.
    match fan.field("resp") {
        Some("1") => subject.push(("dec".into(), "allow".into())),
        Some("2") => subject.push(("dec".into(), "deny".into())),
        Some(v) if v.parse::<u32>().is_err() => {
            return Err(Error::MetaError("Malformed FANOTIFY response".into()))
        }
        _ => missing.push("resp"),
    }
    // __audit_fanotify writes the audit rule number in hexadecimal.
    // With FAN_RESPONSE_INFO_NONE, fan_info=0 is only padding.
    let rule = fan
        .field("fan_info")
        .and_then(|v| u32::from_str_radix(v, 16).ok());
    match (fan.field("fan_type"), rule) {
        (Some("1"), Some(n)) => subject.push(("rule".into(), n.to_string())),
        _ => missing.push("rule"),
    }
    for (key, fields) in [
        ("subj_trust", &mut *subject),
        ("obj_trust", &mut event.object),
    ] {
        if let Some(value) = fan.field(key) {
            fields.push(("trust".into(), value.into()));
        }
        // The kernel uses 2 for unavailable audit trust, not the text sentinel 9.
        if !matches!(fan.field(key), Some("0" | "1")) {
            missing.push(key);
        }
    }
    if let Some(syscall) = group
        .records
        .iter()
        .find(|r| Type::from(r.kind) == Type::Syscall)
    {
        for key in [
            "arch", "syscall", "uid", "gid", "auid", "pid", "ppid", "ses",
        ] {
            if let Some(value) = syscall.field(key) {
                subject.push((
                    if key == "ses" { "sessionid" } else { key }.into(),
                    value.into(),
                ));
            }
        }
        for key in ["exe", "comm"] {
            if let Some(value) = syscall.field(key).and_then(audit_string) {
                subject.push((key.into(), value));
            }
        }
        if let Some(name) = syscall_name(syscall) {
            match name.as_str() {
                "execve" | "execveat" => subject.push(("perm".into(), "execute".into())),
                "open" | "openat" | "openat2" | "creat" => {
                    subject.push(("perm".into(), "open".into()))
                }
                _ => missing.push("unsupported syscall"),
            }
            subject.push(("syscall_name".into(), name));
        } else {
            missing.push("unknown syscall or architecture");
        }
        for key in ["uid", "gid", "pid", "exe"] {
            if !subject.iter().any(|(k, _)| k == key) {
                missing.push(key);
            }
        }
    } else {
        missing.push("SYSCALL");
    }

    // Never select the last name in an unrelated record or guess which
    // of multiple target paths was the subject of the notification.
    let mut paths = group.records.iter().filter(|r| {
        Type::from(r.kind) == Type::Path
            && !matches!(r.field("nametype"), Some("PARENT" | "UNKNOWN"))
    });
    match (paths.next(), paths.next()) {
        (Some(path), None) => match path.field("name").and_then(audit_string) {
            Some(value) => event.object.push(("path".into(), value)),
            None => missing.push("name"),
        },
        (None, _) => missing.push("PATH"),
        _ => missing.push("ambiguous PATH"),
    }

    if !missing.is_empty() {
        subject.push(("incomplete".into(), missing.join(", ")));
    }
    Ok(event)
}

fn syscall_name(record: &Record) -> Option<String> {
    let arch = u32::from_str_radix(record.field("arch")?, 16).ok()?;
    audit::syscall_name(arch, record.field("syscall")?.parse().ok()?)
}

// Kernel strings are quoted, hex-encoded, or (null). Keep the raw bytes
// in the original record when a path cannot be represented as UTF-8.
fn audit_string(value: &str) -> Option<String> {
    if let Some(quoted) = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return Some(quoted.into());
    }
    if value.is_empty() || !value.len().is_multiple_of(2) || !value.is_ascii() {
        return None;
    }
    let bytes = (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes)
        .ok()
        .filter(|value| !value.contains('\0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic Linux audit records in the older response-only and newer
    // FAN_RESPONSE_INFO_AUDIT_RULE formats used by fapolicyd 2.0.3.
    const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/fanotify.txt");

    fn sample() -> Import {
        import(Some(SAMPLE.into())).unwrap()
    }

    #[test]
    fn grouped_fields_outlive_the_native_cursor() {
        let groups: Vec<_> = audit::file(Path::new(SAMPLE)).unwrap().collect();
        assert_eq!(groups[0].int("pid").unwrap(), 11);
        assert_eq!(groups[1].int("pid").unwrap(), 10);
        assert_eq!(groups[0].str("fan_info").unwrap(), "1A");
        assert!(groups[0].int("uid").is_err());
        assert!(audit::file(Path::new("bad\0path")).is_err());
    }

    #[test]
    fn unknown_architecture_cannot_borrow_the_host_syscall_table() {
        let mut group = audit::file(Path::new(SAMPLE)).unwrap().next().unwrap();
        let syscall = group
            .records
            .iter_mut()
            .find(|r| Type::from(r.kind) == Type::Syscall)
            .unwrap();
        syscall.fields.retain(|(key, _)| key != "arch");
        syscall.fields.push(("arch".into(), "ffffffff".into()));
        let event = Parse.parse(&group).unwrap();
        assert_eq!(event.field("syscall"), Some("257"));
        assert!(event.field("perm").is_none());
        assert!(event.field("incomplete").unwrap().contains("architecture"));
    }

    #[test]
    fn grouped_records_retain_context_and_report_failures() {
        let report = sample();
        assert_eq!(
            (report.events.len(), report.rejected, report.ignored),
            (5, 1, 1)
        );
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].0, 14);
        let e = &report.events[0];
        assert_eq!(e.when.unwrap().timestamp_millis(), 1699000000123);
        assert_eq!(e.field("serial"), Some("100"));
        assert_eq!(e.field("dec"), Some("deny"));
        assert_eq!(e.field("fan_info"), Some("1A"));
        assert_eq!(e.rule_id(), Some(26));
        assert_eq!(e.field("trust"), Some("1"));
        assert_eq!(e.object_field("trust"), Some("0"));
        assert_eq!(e.field("perm"), Some("open"));
        assert_eq!(e.uids(), vec![4000000000]);
        assert_eq!(e.field("auid"), Some("4294967295"));
        assert_eq!(e.exe(), Some("/usr/bin/loader"));
        assert_eq!(e.path(), Some("/tmp/a b"));
        assert!(e.raw.contains("type=FANOTIFY"));
        assert_eq!(e.field("incomplete"), None);
    }

    #[test]
    fn concurrent_imports_keep_audit_groups_intact() {
        let start = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..16 {
                        let report = sample();
                        let serials: Vec<_> = report
                            .events
                            .iter()
                            .map(|event| event.field("serial").unwrap())
                            .collect();
                        assert_eq!(serials, ["100", "101", "102", "105", "105"]);
                        assert_eq!((report.rejected, report.ignored), (1, 1));
                    }
                });
            }
        });
    }

    #[test]
    fn filter_can_read_an_independent_cursor() {
        let mut cursor = audit::file(Path::new(SAMPLE)).unwrap();
        let group = cursor
            .next_matching(
                |kind| {
                    if !is_fanotify(kind) {
                        return false;
                    }
                    let mut other = audit::file(Path::new(SAMPLE)).unwrap();
                    other.next().unwrap().serial == 100
                },
                &mut 0,
            )
            .unwrap()
            .unwrap();
        assert_eq!(group.serial, 100);
        assert_eq!(cursor.next().unwrap().serial, 101);
    }

    #[test]
    fn audit_rule_and_trust_are_optional() {
        let report = sample();
        let e = &report.events[1];
        assert_eq!(e.field("syscall_name"), Some("execve"));
        assert_eq!(e.field("perm"), Some("execute"));
        assert_eq!(e.field("dec"), Some("allow"));
        assert_eq!(e.field("trust"), Some("2"));
        assert_eq!(e.rule_id(), None);
        assert!(e.field("incomplete").is_some());
        let e = &report.events[2];
        assert_eq!(e.field("dec"), Some("deny"));
        assert!(e.field("trust").is_none());
        assert!(e.exe().is_none() && e.path().is_none());
        assert!(e.field("incomplete").unwrap().contains("SYSCALL"));
    }

    #[test]
    fn repeated_notifications_and_unknown_values_are_preserved() {
        let report = sample();
        let e = &report.events[3];
        assert_eq!(e.rule_id(), Some(16));
        assert_eq!(e.field("syscall"), Some("123456"));
        assert!(e.field("perm").is_none());
        assert!(e.path().is_none());
        let e = &report.events[4];
        assert_eq!(e.field("resp"), Some("7"));
        assert_eq!(e.field("dec"), None);
        assert_eq!(e.rule_id(), Some(0));
    }
}
