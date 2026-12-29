/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::fs::File;
use std::io::{BufRead, BufReader};

use crate::error::Error;
use crate::events::{audit, context::Context, event::Event, parse};

#[derive(Default)]
pub struct Import {
    pub events: Vec<Event>,
    pub rejected: usize,
    pub ignored: usize,
    /// One-based physical line numbers and a bounded sample of diagnostics.
    pub diagnostics: Vec<(usize, String)>,
}

pub fn import_debug(path: &str) -> Result<Import, Error> {
    import(BufReader::new(File::open(path)?), false)
}

pub fn import_syslog(path: &str) -> Result<Import, Error> {
    import(BufReader::new(File::open(path)?), true)
}

pub fn from_debug(path: &str) -> Result<Vec<Event>, Error> {
    Ok(import_debug(path)?.events)
}

pub fn from_syslog(path: &str) -> Result<Vec<Event>, Error> {
    Ok(import_syslog(path)?.events)
}

pub fn from_auditlog() -> Result<Vec<Event>, Error> {
    audit::events(None)
}

pub fn from_auditlog_file(path: &str) -> Result<Vec<Event>, Error> {
    audit::events(Some(path.to_string()))
}

impl Import {
    fn diagnostic(&mut self, line: usize, reason: &str) {
        if self.diagnostics.len() < 20 {
            self.diagnostics.push((line, reason.to_string()));
        }
    }
}

fn import(reader: impl BufRead, syslog: bool) -> Result<Import, Error> {
    let mut context = Context::default();
    let mut origin = String::new();
    let mut report = Import::default();
    for (index, line) in reader.split(b'\n').enumerate() {
        let line = line?;
        let Ok(text) = std::str::from_utf8(&line) else {
            report.rejected += 1;
            report.diagnostic(index + 1, "Invalid UTF-8");
            context = Context::default();
            continue;
        };
        let text = text.trim_end_matches('\r');
        let message = parse::message(text);
        if syslog && message.origin.is_empty() {
            report.ignored += 1;
            continue;
        }
        if message.origin != origin {
            context = Context::default();
            origin = message.origin.to_string();
        }
        let mut unsupported = false;
        match parse::record(text, message, &mut unsupported) {
            Ok(Some(mut event)) => {
                if unsupported {
                    report.diagnostic(index + 1, "Warning: unsupported escape retained literally");
                }
                context.apply(&mut event);
                report.events.push(event);
            }
            Ok(None) => {
                report.ignored += 1;
                context.observe(message.body);
            }
            Err(reason) => {
                report.rejected += 1;
                report.diagnostic(index + 1, reason);
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_policy_echoes_are_not_rejected_events() {
        let log = b"12/29/26 05:12:16 [ DEBUG ]: Loading rule file:\n\
                    12/29/26 05:12:16 [ DEBUG ]: allow perm=execute all : trust=1\n\
                    12/29/26 05:12:16 [ DEBUG ]: deny_audit perm=open all : ftype=%languages\n\
                    12/29/26 05:12:16 [ DEBUG ]: auid=1000 : path=/usr/bin/printf\n\
                    : path=/tmp/a\n\
                    malformed dec=deny : path=/tmp/b\n";
        let r = import(&log[..], false).unwrap();
        assert_eq!((r.events.len(), r.rejected, r.ignored), (2, 1, 3));
        assert_eq!(r.events[0].path(), Some("/usr/bin/printf"));
        assert_eq!(r.events[1].path(), Some("/tmp/a"));
        assert_eq!(r.diagnostics[0].0, 6);
    }

    #[test]
    fn count_each_record_once() {
        let log = b"# comment\nStarting to listen for events\ndec=allow uid=1000,1001 gid=2,3 : path=/tmp/foo\ndec=deny uid=? : path=?\nrule=9 dec=allow uid=4294967295 : path=/tmp/a\ndec=deny pid=999999999999\n\xff\ndec=deny reason=event-build pid=18 fd=4 mask=0x20 subject_slot=1\n";
        let r = import(&log[..], false).unwrap();
        assert_eq!((r.events.len(), r.rejected, r.ignored), (4, 2, 2));
        assert!(r.events[2].uids().is_empty());
        assert_eq!(r.events[2].field("uid"), Some("4294967295"));
        assert_eq!(r.events[3].rule_id(), None);
        assert_eq!(r.diagnostics[0].0, 6);
        assert_eq!(r.diagnostics[1].0, 7);
    }

    #[test]
    fn syslog_checks_the_logger_tag_not_the_message() {
        let log = b"Jan 20 13:49:05 host other: fapolicyd: rule=3 dec=deny\nJan 20 13:49:06 host fapolicyd[42]: dec=deny reason=event-build\nJan 20 13:49:07 host fapolicyd: auid=1000 : path=/tmp/test\n";
        let r = import(&log[..], true).unwrap();
        assert_eq!((r.events.len(), r.rejected, r.ignored), (2, 0, 1));
        assert_eq!(r.events[0].field("reason"), Some("event-build"));
        assert_eq!(r.events[1].field("dec"), None);
    }

    #[test]
    fn identity_is_scoped_to_the_origin() {
        let hash = "a".repeat(64);
        let text = format!(
            "  Jan 20 11:00:00 föø fapolicyd[1]: Ruleset identity: {hash}\n\
                            Jan 20 11:00:01 föø fapolicyd[1]: rule=1 dec=allow : path=/tmp/p\n\
                            Jan 20 11:00:02 föø fapolicyd[2]: rule=1 dec=deny : path=/tmp/p\n\
                            Jan 20 11:00:03 föø fapolicyd[2]: Ruleset identity: {hash}\n\
                            Jan 20 11:00:04 bar fapolicyd[2]: rule=1 dec=allow : path=/tmp/p\n"
        );
        let r = import(text.as_bytes(), true).unwrap();
        assert_eq!(r.events.len(), 3);
        assert_eq!(r.events[0].policy_identity.as_ref(), Some(&hash));
        assert!(r.events[1..].iter().all(|e| e.policy_identity.is_none()));
    }

    #[test]
    fn unsupported_escape_is_reported_without_losing_the_record() {
        let r = import(r"dec=allow : path=/tmp/a\q".as_bytes(), false).unwrap();
        assert_eq!(r.events[0].path(), Some(r"/tmp/a\q"));
        assert_eq!(r.rejected, 0);
        assert!(r.diagnostics[0].1.starts_with("Warning"));
    }

    #[test]
    fn samples_are_bounded_without_truncating_counts() {
        let log = "dec=deny trailing\n".repeat(90);
        let r = import(log.as_bytes(), false).unwrap();
        assert_eq!(r.rejected, 90);
        assert_eq!(r.diagnostics.len(), 20);
    }
}
