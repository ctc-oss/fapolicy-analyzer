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

use fapolicy_analyzer::events::event::{Event, Perspective};
use fapolicy_analyzer::events::{audit, read};
use fapolicy_analyzer::users::{Group, User};
use fapolicy_rules::db::DB as RulesDB;
use fapolicy_trust::db::DB as TrustDB;
use fapolicy_util::sha::sha256_digest;
use thiserror::Error;

use crate::page::LogSource;
use crate::store::TrustChecks;
use crate::trust::{TrustKind, TrustStatus};

/// Rule ordinals refer to one compiled policy. The GUI displays editor IDs.
#[derive(Debug)]
struct Policy {
    digest: String,
    ids: Vec<usize>,
}

fn policy_digest(rules: &RulesDB) -> Option<String> {
    if rules.validation_error().is_some() {
        return None;
    }
    sha256_digest(rules.compiled().ok()?.as_slice()).ok()
}

impl Policy {
    fn new(rules: &RulesDB) -> Option<Self> {
        Some(Self {
            digest: policy_digest(rules)?,
            ids: rules
                .locations()
                .ok()?
                .into_iter()
                .filter_map(|(_, _, _, id)| id)
                .collect(),
        })
    }

    fn link(&self, event: &Event) -> Option<RuleLink> {
        if event.policy_identity.as_ref()? != &self.digest
            || event.field("reason") == Some("event-build")
            || event.field("dec") == Some("no-opinion")
        {
            return None;
        }
        let ordinal = event.rule_id()?.checked_sub(1)?;
        Some(RuleLink {
            digest: self.digest.clone(),
            id: *self.ids.get(ordinal as usize)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleLink {
    digest: String,
    id: usize,
}

impl RuleLink {
    /// Recheck the draft on activation in case it changed after import.
    pub fn resolve(&self, rules: &RulesDB) -> Option<usize> {
        (policy_digest(rules)? == self.digest).then_some(self.id)
    }
}

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("{0}")]
    Read(#[from] fapolicy_analyzer::error::Error),
    #[error("the log parser failed")]
    Panicked,
}

/// Keep the entire import, including partial events and the original evidence.
/// Only the identity projections require particular grouping keys.
#[derive(Default)]
pub struct EventLog {
    report: read::Import,
    partial: usize,
    policy: Option<Policy>,
}

impl EventLog {
    fn from_report(report: read::Import, rules: &RulesDB) -> Self {
        let partial = report
            .events
            .iter()
            .filter(|e| {
                e.field("incomplete").is_some()
                    || e.field("dec").is_none()
                    || e.field("perm").is_none_or(|p| p == "?")
                    || e.exe().is_none()
                    || e.path().is_none()
                    || e.rule_id().is_none()
            })
            .count();
        let policy = if report.events.iter().any(|e| e.policy_identity.is_some()) {
            Policy::new(rules)
        } else {
            None
        };
        Self {
            report,
            partial,
            policy,
        }
    }

    /// Parse the file and prepare rule links on a worker.
    pub fn load(source: &LogSource, syslog: &str, rules: &RulesDB) -> Result<Self, LoadError> {
        let report = match source {
            LogSource::Syslog => read::import_syslog(syslog)?,
            LogSource::Audit => audit::import(None)?,
            LogSource::DebugLog { path, .. } => read::import_debug(&path.to_string_lossy())?,
        };
        Ok(Self::from_report(report, rules))
    }

    pub fn report(&self) -> &read::Import {
        &self.report
    }

    pub fn partial(&self) -> usize {
        self.partial
    }

    pub fn len(&self) -> usize {
        self.report.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.report.events.is_empty()
    }

    /// Every available path, including records that supply only one side.
    pub fn paths(&self) -> HashSet<&str> {
        self.report
            .events
            .iter()
            .flat_map(|e| [e.exe(), e.path()])
            .flatten()
            .collect()
    }

    /// Include untimed events unless an absolute time limit was requested.
    pub fn since(&self, since: Option<i64>) -> Analysis<'_> {
        Analysis { log: self, since }
    }
}

/// Optional time limit for the syslog and audit pages.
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

    /// RFC3339 syslog and audit times are both absolute instants.
    pub fn since(self, source: &LogSource, now: i64) -> Option<i64> {
        match source {
            LogSource::Syslog | LogSource::Audit => Some(now - self.seconds()),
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

impl AclFilter {
    fn matches(self, event: &Event) -> bool {
        match self {
            Self::All => true,
            Self::User(id) => Perspective::User(id).fit(event),
            Self::Group(id) => Perspective::Group(id).fit(event),
        }
    }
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
                if let Some(trust) = index.get_mut(entry.path()) {
                    if trust.source == source
                        && trust_db
                            .get(entry.path())
                            .is_some_and(|record| entry.matches(record))
                    {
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

/// Logged decisions, independent of whether the daemon was enforcing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    Allowed,
    Partial,
    Denied,
    Fallback,
    Unknown,
}

impl Access {
    fn recorded(event: &Event) -> Self {
        match event.field("dec") {
            Some("allow" | "allow_log" | "allow_audit" | "allow_syslog") => Self::Allowed,
            Some("deny" | "deny_log" | "deny_audit" | "deny_syslog") => Self::Denied,
            Some("no-opinion") => Self::Fallback,
            _ => Self::Unknown,
        }
    }

    fn combined(self, other: Self) -> Self {
        match (self, other) {
            (a, b) if a == b => a,
            (Self::Unknown | Self::Fallback, _) | (_, Self::Unknown | Self::Fallback) => {
                Self::Unknown
            }
            _ => Self::Partial,
        }
    }

    pub fn letter(self) -> char {
        match self {
            Access::Allowed => 'A',
            Access::Partial => 'P',
            Access::Denied => 'D',
            Access::Fallback => 'F',
            Access::Unknown => '?',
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
    /// Original observation index keeps repeated paths independently selectable.
    pub observation: usize,
    /// Logged outcome, even when the daemon was permissive.
    pub access: Access,
    pub perm: String,
    pub rule_id: Option<u32>,
    pub link: Option<RuleLink>,
}

/// The events of a log inside a time window.
#[derive(Clone, Copy)]
pub struct Analysis<'a> {
    log: &'a EventLog,
    since: Option<i64>,
}

impl<'a> Analysis<'a> {
    fn indexed(&self) -> impl Iterator<Item = (usize, &'a Event)> + 'a {
        let since = self.since;
        self.log
            .report
            .events
            .iter()
            .enumerate()
            .filter(move |(_, e)| {
                since.is_none_or(|start| e.when.is_some_and(|when| when.timestamp() >= start))
            })
    }

    pub fn events(&self) -> impl Iterator<Item = &'a Event> + 'a {
        self.indexed().map(|(_, e)| e)
    }

    /// Include observed numeric IDs even when there is no local account.
    pub fn users(&self, users: &[User]) -> Vec<Acl> {
        user_acls(self.events().flat_map(Event::uids).collect(), users)
    }

    pub fn groups(&self, groups: &[Group]) -> Vec<Acl> {
        group_acls(self.events().flat_map(Event::gids).collect(), groups)
    }

    /// Users and groups that ran `subject`.
    pub fn acls_for_subject(
        &self,
        subject: &str,
        users: &[User],
        groups: &[Group],
    ) -> (Vec<Acl>, Vec<Acl>) {
        let mut uids = HashSet::new();
        let mut gids = HashSet::new();
        for event in self.events().filter(|e| e.exe() == Some(subject)) {
            uids.extend(event.uids());
            gids.extend(event.gids());
        }
        (user_acls(uids, users), group_acls(gids, groups))
    }

    /// Subjects with events for `acl`; access is over those events.
    pub fn subjects(&self, acl: AclFilter, trust: &TrustIndex) -> Vec<SubjectRow> {
        let mut decisions = BTreeMap::<&str, Access>::new();
        for event in self.events().filter(|e| acl.matches(e)) {
            if let Some(path) = event.exe() {
                let access = Access::recorded(event);
                decisions
                    .entry(path)
                    .and_modify(|old| *old = old.combined(access))
                    .or_insert(access);
            }
        }
        decisions
            .into_iter()
            .map(|(file, access)| SubjectRow {
                file: file.to_string(),
                trust: trust.get(file),
                access,
            })
            .collect()
    }

    /// Keep each observation, including repeated paths with different decisions.
    pub fn objects(&self, subject: &str, acl: AclFilter, trust: &TrustIndex) -> Vec<ObjectRow> {
        if acl == AclFilter::All {
            return Vec::new();
        }
        let mut rows: Vec<_> = self
            .indexed()
            .filter(|(_, e)| e.exe() == Some(subject) && acl.matches(e))
            .filter_map(|(observation, event)| {
                let file = event.path()?;
                Some(ObjectRow {
                    observation,
                    file: file.to_string(),
                    trust: trust.get(file),
                    access: Access::recorded(event),
                    perm: event.field("perm").unwrap_or("?").to_string(),
                    rule_id: event.rule_id(),
                    link: self
                        .log
                        .policy
                        .as_ref()
                        .and_then(|policy| policy.link(event)),
                })
            })
            .collect();
        rows.sort_by(|a, b| a.file.cmp(&b.file));
        rows
    }
}

fn user_acls(ids: HashSet<u32>, users: &[User]) -> Vec<Acl> {
    principals(ids, users.iter().map(|u| (u.uid, u.name.as_str())), "UID")
}

fn group_acls(ids: HashSet<u32>, groups: &[Group]) -> Vec<Acl> {
    principals(ids, groups.iter().map(|g| (g.gid, g.name.as_str())), "GID")
}

fn principals<'a>(
    ids: HashSet<u32>,
    accounts: impl Iterator<Item = (u32, &'a str)>,
    label: &str,
) -> Vec<Acl> {
    let names: HashMap<_, _> = accounts.collect();
    let mut acls: Vec<_> = ids
        .into_iter()
        .map(|id| Acl {
            id,
            name: names
                .get(&id)
                .map_or_else(|| format!("{label} {id}"), |name| name.to_string()),
        })
        .collect();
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
        let events = vec![
            event("rule=1 dec=allow perm=execute uid=0 gid=0 pid=1 exe=/usr/bin/bash : path=/usr/bin/ls ftype=application/x-executable"),
            event("rule=2 dec=deny_audit perm=open uid=0 gid=0,10 pid=1 exe=/usr/bin/bash : path=/tmp/x.py ftype=text/x-python"),
            event("rule=3 dec=allow perm=open uid=1000 gid=1000 pid=2 exe=/usr/bin/python3 : path=/tmp/x.py ftype=text/x-python"),
            event("rule=4 dec=deny perm=any uid=1000 gid=1000 pid=2 exe=/usr/bin/vi : path=/etc/passwd ftype=text/plain"),
        ];
        EventLog::from_report(
            read::Import {
                events,
                ..Default::default()
            },
            &RulesDB::default(),
        )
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
        assert_eq!(log.partial(), 0);
        let e = &log.report().events[1];
        assert_eq!(e.field("perm"), Some("open"));
        assert_eq!(Access::recorded(e), Access::Denied);
        assert_eq!(e.gids(), vec![0, 10]);
        assert!(e.when.is_none());
    }

    #[test]
    fn debug_import_preserves_partial_observations_and_diagnostics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("debug.log");
        let first = "dec=deny uid=0 exe=/bin/tool trust=0 : trust=1";
        let last = "dec=no-opinion uid=1000 : path=/x";
        std::fs::write(&path, format!(
            "# profiler permissive session started\n{first}\ndec=allow uid=bogus\n{last}\n: path=?\n"
        )).unwrap();
        let source = LogSource::DebugLog {
            path,
            from_profiler: true,
        };
        let log = EventLog::load(&source, "", &RulesDB::default()).unwrap();
        assert_eq!((log.len(), log.partial()), (3, 3));
        let report = log.report();
        assert_eq!((report.ignored, report.rejected), (1, 1));
        assert_eq!(report.diagnostics[0].0, 3);
        let e = &report.events[0];
        assert_eq!(e.raw, first);
        assert_eq!(e.permissive, Some(true));
        assert_eq!(e.field("trust"), Some("0"));
        assert_eq!(e.object_field("trust"), Some("1"));
        assert_eq!(report.events[1].raw, last);
        assert_eq!(log.paths(), HashSet::from(["/bin/tool", "/x"]));
        let analysis = log.since(None);
        let trust = TrustIndex::default();
        assert_eq!(analysis.events().count(), 3);
        assert_eq!(analysis.subjects(AclFilter::All, &trust).len(), 1);
        assert!(analysis
            .objects("/bin/tool", AclFilter::User(0), &trust)
            .is_empty());
    }

    #[test]
    fn syslog_uses_absolute_time_only_when_requested() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("messages");
        std::fs::write(
            &path,
            "2026-12-01T12:00:00+02:00 host fapolicyd[9]: dec=allow uid=0 : path=/a\n\
             Dec  1 12:00:01 host fapolicyd[9]: dec=deny uid=0 : path=/b\n\
             Dec  1 12:00:02 host other[10]: dec=allow uid=0 : path=/c\n",
        )
        .unwrap();
        let log = EventLog::load(
            &LogSource::Syslog,
            path.to_str().unwrap(),
            &RulesDB::default(),
        )
        .unwrap();
        assert_eq!(log.report().ignored, 1);
        let events = &log.report().events;
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0].when.unwrap().to_rfc3339(),
            "2026-12-01T10:00:00+00:00"
        );
        assert_eq!(events[1].timestamp.as_deref(), Some("Dec  1 12:00:01"));
        assert_eq!(events[1].when, None);
        let start = events[0].when.unwrap().timestamp();
        assert_eq!(log.since(None).events().count(), 2);
        assert_eq!(log.since(Some(start)).events().count(), 1);
        assert_eq!(log.since(Some(start + 1)).events().count(), 0);
    }

    #[test]
    fn identities_keep_multiple_credentials_and_unknown_outcomes() {
        let events = vec![
            event("dec=no-opinion uid=0,1000,4294967295 gid=10,1000 exe=/a : path=/x"),
            event("dec=other uid=1000 exe=/a : path=/y"),
            event("uid=1000 exe=/b : path=/z"),
        ];
        let log = EventLog::from_report(
            read::Import {
                events,
                ..Default::default()
            },
            &RulesDB::default(),
        );
        let all = log.since(None);
        let trust = TrustIndex::default();
        assert_eq!(names(&all.users(&users())), ["alice", "root"]);
        assert_eq!(names(&all.groups(&groups())), ["alice", "wheel"]);
        let (u, g) = all.acls_for_subject("/a", &users(), &groups());
        assert_eq!(names(&u), ["alice", "root"]);
        assert_eq!(names(&g), ["alice", "wheel"]);
        assert!(all.subjects(AclFilter::User(u32::MAX), &trust).is_empty());
        assert_eq!(
            all.subjects(AclFilter::User(0), &trust)[0].access,
            Access::Fallback
        );
        assert_eq!(
            all.subjects(AclFilter::User(1000), &trust)[0].access,
            Access::Unknown
        );
        let rows = all.objects("/a", AclFilter::User(1000), &trust);
        assert_eq!(rows[0].rule_id, None);
        assert_eq!(rows[0].perm, "?");
        assert_eq!(rows[0].access, Access::Fallback);
        assert_eq!(rows[1].access, Access::Unknown);
        assert_eq!(
            all.objects("/b", AclFilter::User(1000), &trust)[0].access,
            Access::Unknown
        );
    }

    #[test]
    fn unknown_accounts_and_repeated_paths_remain_selectable() {
        let report = read::Import {
            events: vec![
                event("dec=allow uid=3000000000 gid=2000 exe=/a : path=/x"),
                event("dec=deny uid=3000000000 gid=2000 exe=/a : path=/x"),
            ],
            ..Default::default()
        };
        let log = EventLog::from_report(report, &RulesDB::default());
        let all = log.since(None);
        assert_eq!(names(&all.users(&users())), ["UID 3000000000"]);
        assert_eq!(names(&all.groups(&groups())), ["GID 2000"]);
        let rows = all.objects("/a", AclFilter::User(3_000_000_000), &TrustIndex::default());
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].observation, rows[1].observation);
        assert_eq!(rows[0].access, Access::Allowed);
        assert_eq!(rows[1].access, Access::Denied);
    }

    #[test]
    fn verify_logged_rule_ordinal_and_recheck_edited_policy() {
        use fapolicy_rules::read::deserialize_rules_db;
        let db = deserialize_rules_db("[10.rules]\n# policy\nallow perm=any all : all\n").unwrap();
        let digest = policy_digest(&db).unwrap();
        let mut observed = event("rule=1 dec=allow uid=0 exe=/bin/a : path=/x");
        observed.policy_identity = Some(digest.clone());
        let report = read::Import {
            events: vec![observed],
            ..Default::default()
        };
        let log = EventLog::from_report(report, &db);
        let rows = log
            .since(None)
            .objects("/bin/a", AclFilter::User(0), &TrustIndex::default());
        let link = rows[0].link.as_ref().unwrap();
        assert_eq!(link.resolve(&db), Some(1));
        let edited = deserialize_rules_db("[10.rules]\ndeny perm=any all : all\n").unwrap();
        assert_eq!(link.resolve(&edited), None);
        let policy = Policy::new(&db).unwrap();
        for record in [
            "rule=0 dec=allow",
            "rule=2 dec=allow",
            "rule=1 dec=no-opinion",
            "rule=1 dec=deny reason=event-build",
        ] {
            let mut e = event(record);
            e.policy_identity = Some(digest.clone());
            assert!(policy.link(&e).is_none());
        }
        let mut unverified = event("rule=1 dec=allow");
        assert!(policy.link(&unverified).is_none());
        unverified.policy_identity = policy_digest(&edited);
        assert!(policy.link(&unverified).is_none());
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
        assert_eq!(objects[0].rule_id, Some(2));
        assert_eq!(objects[1].perm, "execute");
        let wheel = all.objects("/usr/bin/bash", AclFilter::Group(10), &trust);
        assert_eq!(wheel.len(), 1);
    }

    #[test]
    fn time_window_filters_timed_events_only() {
        let mut log = sample_log();
        log.report.events[0].when = Some("1970-01-01T01:01:40+01:00".parse().unwrap());
        log.report.events[1].when = Some("1970-01-01T00:03:20Z".parse().unwrap());
        let since = log.since(Some(150));
        let files: Vec<_> = since
            .subjects(AclFilter::User(0), &TrustIndex::default())
            .into_iter()
            .map(|s| (s.file, s.access))
            .collect();
        assert_eq!(files, vec![("/usr/bin/bash".to_string(), Access::Denied)]);
        // Explicit absolute windows exclude records without a known instant.
        assert_eq!(since.users(&users()).len(), 1);
        assert_eq!(log.since(None).users(&users()).len(), 2);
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
            window.since(&LogSource::Syslog, 1_000_000),
            Some(1_000_000 - 172_800)
        );
        assert_eq!(
            window.since(&LogSource::Audit, 1_000_000),
            Some(1_000_000 - 172_800)
        );
        let debug = LogSource::DebugLog {
            path: "/tmp/x".into(),
            from_profiler: false,
        };
        assert_eq!(window.since(&debug, 1_000_000), None);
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
                record: db.get(path).expect("fixture").clone(),
                status,
                destination: None,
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
