// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! fapolicyd event analysis for the policy analysis page, replacing the
//! fapolicy-pyo3 `EventLog` (`by_user`, `by_group`, `by_subject`, `subjects`,
//! `begin`), `load_syslog` / `load_auditlog` / `load_debuglog` and the list
//! building in `policy_rules_admin_page.py`. GTK-free.
//!
//! Events are read once into [`EventLog`]; every list is a query over the events
//! inside the selected time window ([`Analysis`]). Trust columns come from a
//! [`TrustIndex`] built from the system's trust database (source) and the trust
//! check results (status), so they follow trust changes without re-reading the log.

pub mod details;
pub mod markup;

use std::collections::{BTreeMap, HashMap, HashSet};

use fapolicy_analyzer::events::event::Event;
use fapolicy_analyzer::events::read;
use fapolicy_analyzer::users::{Group, User};
use fapolicy_rules::Decision;
use fapolicy_trust::db::DB as TrustDB;
use thiserror::Error;

use crate::page::LogSource;
use crate::store::TrustChecks;
use crate::trust::{TrustKind, TrustStatus};

/// One event, reduced to what the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEvent {
    pub rule_id: i32,
    pub allowed: bool,
    /// `open`, `execute` or `any`
    pub perm: String,
    pub uid: i32,
    pub gids: Vec<i32>,
    pub subject: String,
    pub object: String,
    /// Seconds since the epoch as recorded in the log (see [`TimeWindow`]).
    pub when: Option<i64>,
}

impl LogEvent {
    /// `None` for events without an executable subject or a path object, which
    /// the analysis cannot place (the Rust analysis behind the Python UI
    /// panicked on them).
    fn from_event(event: &Event) -> Option<LogEvent> {
        let perm = event.perm.to_string();
        Some(LogEvent {
            rule_id: event.rule_id,
            allowed: matches!(
                event.dec,
                Decision::Allow | Decision::AllowLog | Decision::AllowSyslog | Decision::AllowAudit
            ),
            perm: perm.strip_prefix("perm=").unwrap_or(&perm).to_string(),
            uid: event.uid,
            gids: event.gid.clone(),
            subject: event.subj.exe()?,
            object: event.obj.path()?,
            when: event.when.map(|t| t.timestamp()),
        })
    }

    fn has_user(&self, uid: u32) -> bool {
        i64::from(self.uid) == i64::from(uid)
    }

    fn has_group(&self, gid: u32) -> bool {
        self.gids.iter().any(|g| i64::from(*g) == i64::from(gid))
    }

    fn matches(&self, acl: AclFilter) -> bool {
        match acl {
            AclFilter::All => true,
            AclFilter::User(uid) => self.has_user(uid),
            AclFilter::Group(gid) => self.has_group(gid),
        }
    }
}

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("{0}")]
    Read(#[from] fapolicy_analyzer::error::Error),
    #[error("the log parser failed")]
    Panicked,
}

/// All events read from one log.
#[derive(Debug, Clone, Default)]
pub struct EventLog {
    events: Vec<LogEvent>,
    /// Events dropped because they had no subject executable or object path.
    pub skipped: usize,
}

impl EventLog {
    pub fn from_events(events: &[Event]) -> EventLog {
        let converted: Vec<LogEvent> = events.iter().filter_map(LogEvent::from_event).collect();
        EventLog {
            skipped: events.len() - converted.len(),
            events: converted,
        }
    }

    /// Read a log (blocking; run it on a worker). `syslog` is the configured
    /// `syslog_file_path`.
    pub fn load(source: &LogSource, syslog: &str) -> Result<EventLog, LoadError> {
        let events = match source {
            LogSource::Syslog => read::from_syslog(syslog)?,
            LogSource::Audit => read::from_auditlog()?,
            LogSource::DebugLog { path, .. } => read::from_debug(&path.to_string_lossy())?,
        };
        Ok(EventLog::from_events(&events))
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Some events carry no time, so time filtering cannot apply to them (the
    /// syslog is not in `RSYSLOG_FileFormat`).
    pub fn has_untimed_events(&self) -> bool {
        self.events.iter().any(|e| e.when.is_none())
    }

    /// Every subject and object path in the log.
    pub fn paths(&self) -> HashSet<&str> {
        self.events
            .iter()
            .flat_map(|e| [e.subject.as_str(), e.object.as_str()])
            .collect()
    }

    /// Events since `since` (inclusive); events without a time always count.
    pub fn since(&self, since: Option<i64>) -> Analysis<'_> {
        Analysis { log: self, since }
    }
}

/// The time window of the syslog and audit pages ("Showing events since 1 Hour").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeWindow {
    pub amount: u32,
    pub unit: TimeUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    Minutes,
    Hours,
    Days,
}

impl TimeUnit {
    pub const ALL: [TimeUnit; 3] = [TimeUnit::Minutes, TimeUnit::Hours, TimeUnit::Days];

    pub fn seconds(self) -> i64 {
        match self {
            TimeUnit::Minutes => 60,
            TimeUnit::Hours => 3600,
            TimeUnit::Days => 86400,
        }
    }

    /// Singular name used in the time bar (`get_unit_str`; untranslated there).
    pub fn singular(self) -> &'static str {
        match self {
            TimeUnit::Minutes => "Minute",
            TimeUnit::Hours => "Hour",
            TimeUnit::Days => "Day",
        }
    }
}

impl Default for TimeWindow {
    fn default() -> Self {
        TimeWindow {
            amount: 1,
            unit: TimeUnit::Hours,
        }
    }
}

impl TimeWindow {
    pub fn seconds(self) -> i64 {
        i64::from(self.amount) * self.unit.seconds()
    }

    /// "1 Hour", "3 Days"
    pub fn display(self) -> String {
        let plural = if self.amount > 1 { "s" } else { "" };
        format!("{} {}{plural}", self.amount, self.unit.singular())
    }

    /// Start of the window for a log. Syslog times are local wall-clock times
    /// read as UTC, so the local UTC offset is added, as Python did; audit times
    /// are real epoch seconds. Debug logs carry no times and are not filtered.
    pub fn since(self, source: &LogSource, now: i64, utc_offset: i64) -> Option<i64> {
        match source {
            LogSource::Syslog => Some(now + utc_offset - self.seconds()),
            LogSource::Audit => Some(now - self.seconds()),
            LogSource::DebugLog { .. } => None,
        }
    }
}

/// A user or group in the ACL lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Acl {
    pub id: u32,
    pub name: String,
}

/// The user or group the subject and object lists are limited to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AclFilter {
    All,
    User(u32),
    Group(u32),
}

/// Where a file's trust comes from (`ST`, `AT`, `U`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrustSource {
    System,
    Ancillary,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileTrust {
    pub source: TrustSource,
    pub status: TrustStatus,
}

impl FileTrust {
    pub const UNKNOWN: FileTrust = FileTrust {
        source: TrustSource::Unknown,
        status: TrustStatus::Unknown,
    };

    pub fn is_trusted(self) -> bool {
        self.source != TrustSource::Unknown && self.status == TrustStatus::Trusted
    }

    pub fn kind(self) -> Option<TrustKind> {
        match self.source {
            TrustSource::System => Some(TrustKind::System),
            TrustSource::Ancillary => Some(TrustKind::Ancillary),
            TrustSource::Unknown => None,
        }
    }
}

/// Trust of the files in a log.
#[derive(Debug, Clone, Default)]
pub struct TrustIndex(HashMap<String, FileTrust>);

impl TrustIndex {
    /// Source from the trust database; status from the latest checks (unknown
    /// until a check has covered the file, as in the Python UI before its trust
    /// lists loaded).
    pub fn build(log: &EventLog, trust_db: &TrustDB, checks: &TrustChecks) -> TrustIndex {
        let paths = log.paths();
        let mut index: HashMap<String, FileTrust> = paths
            .iter()
            .filter_map(|path| {
                let rec = trust_db.get(path)?;
                let source = if rec.is_system() {
                    TrustSource::System
                } else if rec.is_ancillary() {
                    TrustSource::Ancillary
                } else {
                    return None;
                };
                Some((
                    path.to_string(),
                    FileTrust {
                        source,
                        status: TrustStatus::Unknown,
                    },
                ))
            })
            .collect();
        for (kind, source) in [
            (TrustKind::System, TrustSource::System),
            (TrustKind::Ancillary, TrustSource::Ancillary),
        ] {
            for entry in &checks.get(kind).entries {
                if let Some(trust) = index.get_mut(entry.path.as_str()) {
                    if trust.source == source {
                        trust.status = entry.status;
                    }
                }
            }
        }
        TrustIndex(index)
    }

    pub fn get(&self, path: &str) -> FileTrust {
        self.0.get(path).copied().unwrap_or(FileTrust::UNKNOWN)
    }
}

/// How a subject's events in view were decided (`A`, `P`, `D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    Allowed,
    Partial,
    Denied,
}

impl Access {
    pub fn letter(self) -> char {
        match self {
            Access::Allowed => 'A',
            Access::Partial => 'P',
            Access::Denied => 'D',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectRow {
    pub file: String,
    pub trust: FileTrust,
    pub access: Access,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectRow {
    pub file: String,
    pub trust: FileTrust,
    /// `Allowed` or `Denied`, from the decision of the (last) event.
    pub access: Access,
    pub perm: String,
    pub rule_id: i32,
}

/// The events of a log inside a time window.
#[derive(Debug, Clone, Copy)]
pub struct Analysis<'a> {
    log: &'a EventLog,
    since: Option<i64>,
}

impl<'a> Analysis<'a> {
    fn events(&self) -> impl Iterator<Item = &'a LogEvent> + 'a {
        let since = self.since;
        self.log
            .events
            .iter()
            .filter(move |e| match (e.when, since) {
                (Some(when), Some(since)) => when >= since,
                _ => true,
            })
    }

    /// Known users with events, by name.
    pub fn users(&self, users: &[User]) -> Vec<Acl> {
        let uids: HashSet<i32> = self.events().map(|e| e.uid).collect();
        sorted_acls(
            users
                .iter()
                .filter(|u| i32::try_from(u.uid).is_ok_and(|uid| uids.contains(&uid)))
                .map(|u| Acl {
                    id: u.uid,
                    name: u.name.clone(),
                }),
        )
    }

    /// Known groups with events, by name.
    pub fn groups(&self, groups: &[Group]) -> Vec<Acl> {
        let gids: HashSet<i32> = self.events().flat_map(|e| e.gids.iter().copied()).collect();
        sorted_acls(
            groups
                .iter()
                .filter(|g| i32::try_from(g.gid).is_ok_and(|gid| gids.contains(&gid)))
                .map(|g| Acl {
                    id: g.gid,
                    name: g.name.clone(),
                }),
        )
    }

    /// Users and groups that ran `subject`.
    pub fn acls_for_subject(
        &self,
        subject: &str,
        users: &[User],
        groups: &[Group],
    ) -> (Vec<Acl>, Vec<Acl>) {
        let events: Vec<&LogEvent> = self.events().filter(|e| e.subject == subject).collect();
        let users = users
            .iter()
            .filter(|u| events.iter().any(|e| e.has_user(u.uid)))
            .map(|u| Acl {
                id: u.uid,
                name: u.name.clone(),
            });
        let groups = groups
            .iter()
            .filter(|g| events.iter().any(|e| e.has_group(g.gid)))
            .map(|g| Acl {
                id: g.gid,
                name: g.name.clone(),
            });
        (sorted_acls(users), sorted_acls(groups))
    }

    /// Subjects with events for `acl`; access is over those events.
    pub fn subjects(&self, acl: AclFilter, trust: &TrustIndex) -> Vec<SubjectRow> {
        let mut decisions: BTreeMap<&str, (bool, bool)> = BTreeMap::new();
        for event in self.events().filter(|e| e.matches(acl)) {
            let (allowed, denied) = decisions.entry(event.subject.as_str()).or_default();
            if event.allowed {
                *allowed = true;
            } else {
                *denied = true;
            }
        }
        decisions
            .into_iter()
            .map(|(file, decided)| SubjectRow {
                file: file.to_string(),
                trust: trust.get(file),
                access: match decided {
                    (true, false) => Access::Allowed,
                    (false, true) => Access::Denied,
                    _ => Access::Partial,
                },
            })
            .collect()
    }

    /// Objects `subject` accessed as `acl`, one row per object (its last event).
    pub fn objects(&self, subject: &str, acl: AclFilter, trust: &TrustIndex) -> Vec<ObjectRow> {
        let mut rows: BTreeMap<&str, &LogEvent> = BTreeMap::new();
        for event in self
            .events()
            .filter(|e| e.subject == subject && acl != AclFilter::All && e.matches(acl))
        {
            rows.insert(event.object.as_str(), event);
        }
        rows.into_iter()
            .map(|(file, event)| ObjectRow {
                file: file.to_string(),
                trust: trust.get(file),
                access: if event.allowed {
                    Access::Allowed
                } else {
                    Access::Denied
                },
                perm: event.perm.clone(),
                rule_id: event.rule_id,
            })
            .collect()
    }
}

fn sorted_acls(acls: impl Iterator<Item = Acl>) -> Vec<Acl> {
    let mut acls: Vec<Acl> = acls.collect::<HashSet<_>>().into_iter().collect();
    acls.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    acls
}

#[cfg(test)]
pub(crate) mod tests {
    use std::rc::Rc;

    use fapolicy_analyzer::events::parse::parse_event;

    use super::*;
    use crate::trust::TrustEntry;

    pub(crate) fn event(line: &str) -> Event {
        parse_event(line).expect("event").1
    }

    pub(crate) fn sample_log() -> EventLog {
        EventLog::from_events(&[
            event("rule=1 dec=allow perm=execute uid=0 gid=0 pid=1 exe=/usr/bin/bash : path=/usr/bin/ls ftype=application/x-executable"),
            event("rule=2 dec=deny_audit perm=open uid=0 gid=0,10 pid=1 exe=/usr/bin/bash : path=/tmp/x.py ftype=text/x-python"),
            event("rule=3 dec=allow perm=open uid=1000 gid=1000 pid=2 exe=/usr/bin/python3 : path=/tmp/x.py ftype=text/x-python"),
            event("rule=4 dec=deny perm=any uid=1000 gid=1000 pid=2 exe=/usr/bin/vi : path=/etc/passwd ftype=text/plain"),
        ])
    }

    pub(crate) fn users() -> Vec<User> {
        vec![
            User {
                name: "root".into(),
                uid: 0,
                gid: 0,
                home: "/root".into(),
                shell: "/bin/bash".into(),
            },
            User {
                name: "alice".into(),
                uid: 1000,
                gid: 1000,
                home: "/home/alice".into(),
                shell: "/bin/bash".into(),
            },
            User {
                name: "nobody".into(),
                uid: 65534,
                gid: 65534,
                home: "/".into(),
                shell: "/sbin/nologin".into(),
            },
        ]
    }

    pub(crate) fn groups() -> Vec<Group> {
        vec![
            Group {
                name: "root".into(),
                gid: 0,
                users: vec![],
            },
            Group {
                name: "wheel".into(),
                gid: 10,
                users: vec!["alice".into()],
            },
            Group {
                name: "alice".into(),
                gid: 1000,
                users: vec![],
            },
        ]
    }

    fn names(acls: &[Acl]) -> Vec<&str> {
        acls.iter().map(|a| a.name.as_str()).collect()
    }

    #[test]
    fn converts_events() {
        let log = sample_log();
        assert_eq!(log.len(), 4);
        assert_eq!(log.skipped, 0);
        let e = &log.events[1];
        assert_eq!(e.perm, "open");
        assert!(!e.allowed);
        assert_eq!(e.gids, vec![0, 10]);
        assert!(log.has_untimed_events());
    }

    #[test]
    fn users_and_groups_with_events() {
        let log = sample_log();
        let all = log.since(None);
        assert_eq!(names(&all.users(&users())), vec!["alice", "root"]);
        assert_eq!(
            names(&all.groups(&groups())),
            vec!["alice", "root", "wheel"]
        );
        let (u, g) = all.acls_for_subject("/usr/bin/bash", &users(), &groups());
        assert_eq!(names(&u), vec!["root"]);
        assert_eq!(names(&g), vec!["root", "wheel"]);
    }

    #[test]
    fn subject_access_is_per_acl() {
        let log = sample_log();
        let all = log.since(None);
        let trust = TrustIndex::default();
        let subjects = all.subjects(AclFilter::All, &trust);
        let access: Vec<_> = subjects
            .iter()
            .map(|s| (s.file.as_str(), s.access))
            .collect();
        assert_eq!(
            access,
            vec![
                ("/usr/bin/bash", Access::Partial),
                ("/usr/bin/python3", Access::Allowed),
                ("/usr/bin/vi", Access::Denied),
            ]
        );
        // only the wheel event: bash denied
        let wheel = all.subjects(AclFilter::Group(10), &trust);
        assert_eq!(wheel.len(), 1);
        assert_eq!(wheel[0].access, Access::Denied);
    }

    #[test]
    fn objects_need_an_acl() {
        let log = sample_log();
        let all = log.since(None);
        let trust = TrustIndex::default();
        assert!(all
            .objects("/usr/bin/bash", AclFilter::All, &trust)
            .is_empty());
        let objects = all.objects("/usr/bin/bash", AclFilter::User(0), &trust);
        assert_eq!(objects.len(), 2);
        assert_eq!(objects[0].file, "/tmp/x.py");
        assert_eq!(objects[0].access, Access::Denied);
        assert_eq!(objects[0].rule_id, 2);
        assert_eq!(objects[1].perm, "execute");
        let wheel = all.objects("/usr/bin/bash", AclFilter::Group(10), &trust);
        assert_eq!(wheel.len(), 1);
    }

    #[test]
    fn time_window_filters_timed_events_only() {
        let mut log = sample_log();
        log.events[0].when = Some(100);
        log.events[1].when = Some(200);
        let since = log.since(Some(150));
        let files: Vec<_> = since
            .subjects(AclFilter::User(0), &TrustIndex::default())
            .into_iter()
            .map(|s| (s.file, s.access))
            .collect();
        assert_eq!(files, vec![("/usr/bin/bash".to_string(), Access::Denied)]);
        // untimed events stay
        assert_eq!(since.users(&users()).len(), 2);
    }

    #[test]
    fn window_start_per_source() {
        let window = TimeWindow {
            amount: 2,
            unit: TimeUnit::Days,
        };
        assert_eq!(window.display(), "2 Days");
        assert_eq!(TimeWindow::default().display(), "1 Hour");
        assert_eq!(
            window.since(&LogSource::Syslog, 1_000_000, -14400),
            Some(1_000_000 - 14400 - 172_800)
        );
        assert_eq!(
            window.since(&LogSource::Audit, 1_000_000, -14400),
            Some(1_000_000 - 172_800)
        );
        let debug = LogSource::DebugLog {
            path: "/tmp/x".into(),
            from_profiler: false,
        };
        assert_eq!(window.since(&debug, 1_000_000, 0), None);
    }

    #[test]
    fn trust_index_uses_source_and_matching_check() {
        let log = sample_log();
        let mut db = TrustDB::default();
        db.put(fapolicy_trust::db::Rec::from_source(
            fapolicy_trust::Trust::new("/usr/bin/bash", 1, "a"),
            fapolicy_trust::source::TrustSource::System,
        ));
        db.put(fapolicy_trust::db::Rec::from_source(
            fapolicy_trust::Trust::new("/tmp/x.py", 1, "b"),
            fapolicy_trust::source::TrustSource::Ancillary,
        ));
        let mut checks = TrustChecks::default();
        let entry = |path: &str, status| {
            Rc::new(TrustEntry {
                path: path.into(),
                size: 1,
                hash: "a".into(),
                status,
                actual: None,
            })
        };
        checks
            .system
            .entries
            .push(entry("/usr/bin/bash", TrustStatus::Trusted));
        // a system check of an ancillary path does not count
        checks
            .system
            .entries
            .push(entry("/tmp/x.py", TrustStatus::Trusted));
        checks
            .ancillary
            .entries
            .push(entry("/tmp/x.py", TrustStatus::Discrepancy));
        let index = TrustIndex::build(&log, &db, &checks);
        assert_eq!(
            index.get("/usr/bin/bash"),
            FileTrust {
                source: TrustSource::System,
                status: TrustStatus::Trusted
            }
        );
        assert_eq!(
            index.get("/tmp/x.py"),
            FileTrust {
                source: TrustSource::Ancillary,
                status: TrustStatus::Discrepancy
            }
        );
        assert_eq!(index.get("/usr/bin/vi"), FileTrust::UNKNOWN);
    }
}
