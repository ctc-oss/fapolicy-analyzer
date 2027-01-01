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

//! A display row is one observation, regardless of missing credentials, paths
//! or repeated values. Keep the original event for evidence and rule lookup.

use std::cmp::Ordering;
use std::fmt::Write;

use gtk::glib::{self, Unichar, UnicodeType};

use super::{Event, EventLog, FileTrust, RuleLink, TrustIndex, TrustSource};
use crate::i18n::tr;
use crate::trust::TrustStatus;

/// Match event_list._text. In particular GTK must never receive a NUL or
/// treat embedded record separators as extra rows of evidence.
pub fn text(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            ' '..='~' => result.push(c),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            _ if matches!(
                c.unicode_type(),
                UnicodeType::Control
                    | UnicodeType::Format
                    | UnicodeType::Unassigned
                    | UnicodeType::PrivateUse
                    | UnicodeType::LineSeparator
                    | UnicodeType::ParagraphSeparator
                    | UnicodeType::SpaceSeparator
            ) =>
            {
                let code = c as u32;
                let _ = match code {
                    0..=255 => write!(result, "\\x{code:02x}"),
                    256..=65535 => write!(result, "\\u{code:04x}"),
                    _ => write!(result, "\\U{code:08x}"),
                };
            }
            _ => result.push(c),
        }
    }
    result
}

pub(super) fn partial(e: &Event) -> bool {
    e.field("incomplete").is_some()
        || e.field("dec").is_none()
        || e.field("perm").is_none_or(|p| p == "?")
        || e.exe().is_none()
        || e.path().is_none()
        || e.rule_id().is_none()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Login(Option<String>);

impl Login {
    fn from_event(event: &Event) -> Self {
        Self(event.field("auid").map(str::to_owned))
    }

    pub fn label(&self) -> String {
        match self.0.as_deref() {
            None => tr("Not logged"),
            Some("4294967295") => tr("Unset (4294967295)"),
            Some(value) => text(value),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Column {
    Time,
    Decision,
    Rule,
    Login,
    User,
    Group,
    Subject,
    Object,
}

impl Column {
    pub const ALL: [Self; 8] = [
        Self::Time,
        Self::Decision,
        Self::Rule,
        Self::Login,
        Self::User,
        Self::Group,
        Self::Subject,
        Self::Object,
    ];

    pub fn title(self) -> String {
        tr(match self {
            Self::Time => "Time",
            Self::Decision => "Decision",
            Self::Rule => "Rule",
            Self::Login => "AUID",
            Self::User => "UID",
            Self::Group => "GID",
            Self::Subject => "Subject",
            Self::Object => "Object",
        })
    }
}

#[derive(Default)]
pub struct Query {
    pub login: Option<Login>,
    pub since: Option<i64>,
    search: String,
}

impl Query {
    pub fn set_search(&mut self, search: &str) {
        self.search = glib::casefold(text(search)).into();
    }
}

/// Precompute the searchable values on the import worker. The index remains
/// stable across sorting and filtering. It is never a visible row number.
pub struct Record {
    pub index: usize,
    login: Login,
    when: Option<(i64, u32)>,
    cells: [String; 8],
    search: String,
}

fn number(value: &str) -> Option<u32> {
    value.split(',').next()?.parse().ok()
}

impl Record {
    fn new(index: usize, e: &Event) -> Self {
        let login = Login::from_event(e);
        let value = |field: Option<&str>| text(field.unwrap_or("—"));
        let cells = [
            value(e.timestamp.as_deref()),
            value(e.field("dec")),
            value(e.field("rule")),
            login.label(),
            value(e.field("uid")),
            value(e.field("gid")),
            value(e.field("exe")),
            value(e.object_field("path")),
        ];
        // Escaped values contain no newlines. A match never spans fields.
        let mut search = cells.join("\n");
        search.push('\n');
        search.push_str(&text(&e.raw));
        Self {
            index,
            login,
            when: e.when.map(|t| (t.timestamp(), t.timestamp_subsec_nanos())),
            cells,
            search: glib::casefold(search).into(),
        }
    }

    pub fn cell(&self, column: Column) -> &str {
        &self.cells[column as usize]
    }

    pub fn matches(&self, query: &Query) -> bool {
        query
            .since
            .is_none_or(|start| self.when.is_some_and(|(t, _)| t >= start))
            && query
                .login
                .as_ref()
                .is_none_or(|login| login == &self.login)
            && self.search.contains(&query.search)
    }

    pub fn compare(&self, other: &Self, column: Column) -> Ordering {
        let (a, b) = (self.cell(column), other.cell(column));
        match column {
            Column::Time => self.when.cmp(&other.when),
            Column::Rule | Column::User | Column::Group => number(a).cmp(&number(b)),
            Column::Login => self
                .login
                .0
                .as_deref()
                .and_then(number)
                .cmp(&other.login.0.as_deref().and_then(number)),
            _ => Ordering::Equal,
        }
        .then_with(|| a.cmp(b))
    }
}

fn trust(value: Option<&str>, current: Option<FileTrust>) -> String {
    let recorded = tr(match value {
        Some("1") => "trusted",
        Some("0") => "untrusted",
        _ => "unknown",
    });
    let source = tr(match current.map(|t| t.source) {
        None => "unknown",
        Some(TrustSource::System) => "system",
        Some(TrustSource::Ancillary) => "ancillary",
        Some(TrustSource::Unknown) => "no match",
    });
    let status = tr(match current.unwrap_or(FileTrust::UNKNOWN).status {
        TrustStatus::Trusted => "verified",
        TrustStatus::Discrepancy => "discrepancy",
        _ => "unknown",
    });
    tr("logged {recorded}   ·   current inventory {source} ({status})")
        .replace("{recorded}", &recorded)
        .replace("{source}", &source)
        .replace("{status}", &status)
}

fn fields(values: &[(String, String)]) -> String {
    if values.is_empty() {
        return tr("Not logged");
    }
    let mut sorted = values.iter().collect::<Vec<_>>();
    sorted.sort_by_key(|(key, _)| key);
    sorted
        .into_iter()
        .map(|(k, v)| format!("{}={}", text(k), text(v)))
        .collect::<Vec<_>>()
        .join("   ")
}

impl EventLog {
    pub fn records(&self) -> Vec<Record> {
        self.report
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| Record::new(i, e))
            .collect()
    }

    /// Login choices reflect the active time window, before text filtering.
    pub fn logins(&self, since: Option<i64>) -> Vec<Login> {
        let mut logins: Vec<_> = self
            .since(since)
            .events()
            .map(Login::from_event)
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        logins.sort_by(|a, b| {
            a.0.as_deref()
                .unwrap_or("None")
                .cmp(b.0.as_deref().unwrap_or("None"))
        });
        logins
    }

    pub fn summary(&self, shown: u32) -> String {
        tr("Showing {shown} of {imported} imported    ·    {partial} partial    ·    {rejected} rejected    ·    {ignored} ignored")
            .replace("{shown}", &shown.to_string())
            .replace("{imported}", &self.len().to_string())
            .replace("{partial}", &self.partial().to_string())
            .replace("{rejected}", &self.report.rejected.to_string())
            .replace("{ignored}", &self.report.ignored.to_string())
    }

    pub fn diagnostics(&self) -> Vec<String> {
        self.report
            .diagnostics
            .iter()
            .map(|(line, reason)| {
                tr("Line {line} · {reason}")
                    .replace("{line}", &line.to_string())
                    .replace("{reason}", &text(reason))
            })
            .collect()
    }

    pub fn rule_link(&self, index: usize) -> Option<RuleLink> {
        self.policy.as_ref()?.link(self.report.events.get(index)?)
    }

    pub fn evidence(&self, index: usize, inventory: &TrustIndex) -> Option<String> {
        let e = self.report.events.get(index)?;
        let mut lines = Vec::new();
        if partial(e) {
            lines.push(tr("Partial record"));
        }
        if e.permissive == Some(true) {
            lines.push(tr(
                "Permissive mode. A denial decision may have been allowed.",
            ));
        }
        if e.field("dec") == Some("no-opinion") {
            lines.push(tr("No opinion recorded. A fallback decision may apply."));
        }
        if e.rule_id() == Some(0) {
            lines.push(tr("Rule zero does not identify a policy rule."));
        } else if e.rule_id().is_some() && self.rule_link(index).is_none() {
            lines.push(tr(
                "The logged rule could not be verified against the current policy.",
            ));
        }
        if let Some(policy) = &e.policy_identity {
            lines.push(format!("{}  {}", tr("Policy"), text(policy)));
        }
        let lookup = |path: Option<&str>| {
            path.filter(|p| p.starts_with('/'))
                .map(|p| inventory.get(p))
        };
        let mut add = |label: &str, value: String| lines.push(format!("{}  ·  {value}", tr(label)));
        add("Subject trust", trust(e.field("trust"), lookup(e.exe())));
        add(
            "Object trust",
            trust(e.object_field("trust"), lookup(e.path())),
        );
        add("Subject fields", fields(&e.subject));
        add("Object fields", fields(&e.object));
        if !e.raw.is_empty() {
            add("Record", text(&e.raw));
        }
        Some(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::tests::event;
    use fapolicy_analyzer::events::read::Import;

    fn log(events: Vec<Event>) -> EventLog {
        EventLog::from_report(
            Import {
                events,
                ..Import::default()
            },
            &Default::default(),
        )
    }

    #[test]
    fn all_events_includes_partial_records_and_preserves_import_totals() {
        let mut log = log(vec![
            event("rule=1 dec=allow perm=open exe=/a : path=/x"),
            event("dec=deny uid=7"),
        ]);
        log.report.rejected = 9;
        log.report.ignored = 3;
        log.report.diagnostics = vec![(11, "bad\nrow\0".into()), (17, "é\t\r".into())];
        assert_eq!(
            log.summary(0),
            "Showing 0 of 2 imported    ·    1 partial    ·    9 rejected    ·    3 ignored"
        );
        assert_eq!(
            log.diagnostics(),
            [r"Line 11 · bad\nrow\x00", r"Line 17 · é\t\r"]
        );
        let rows = log.records();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].cell(Column::Object), "—");
        let info = log.evidence(1, &TrustIndex::default()).unwrap();
        assert!(info.starts_with("Partial record\n"));
        assert!(info.contains("current inventory unknown (unknown)"));
        assert!(log.evidence(2, &TrustIndex::default()).is_none());
    }

    #[test]
    fn login_window_and_raw_search_are_independent_filters() {
        let mut log = log(vec![
            event("dec=deny auid=4294967295 uid=7"),
            event("dec=deny uid=7"),
            event("dec=deny auid=7 uid=7"),
        ]);
        log.report.events[0].when = Some("1970-01-01T00:03:20Z".parse().unwrap());
        log.report.events[1].when = Some("1970-01-01T00:01:40Z".parse().unwrap());
        log.report.events[0].raw = "Straße\nhidden".into();
        let labels = |since| {
            log.logins(since)
                .iter()
                .map(Login::label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(None), ["Unset (4294967295)", "7", "Not logged"]);
        assert_eq!(labels(Some(200)), ["Unset (4294967295)"]);
        let rows = log.records();
        let mut query = Query::default();
        let hits = |q: &Query| {
            rows.iter()
                .filter(|r| r.matches(q))
                .map(|r| r.index)
                .collect::<Vec<_>>()
        };
        assert_eq!(hits(&query), [0, 1, 2]);
        query.login = Some(Login(None));
        assert_eq!(hits(&query), [1]);
        query.set_search("DeNy");
        assert_eq!(hits(&query), [1]);
        query.since = Some(200);
        assert!(hits(&query).is_empty());
        query.login = Some(Login(Some(u32::MAX.to_string())));
        query.set_search(r"STRASSE\nHID");
        assert_eq!(hits(&query), [0]);
        query.set_search("missing");
        assert!(hits(&query).is_empty());
    }

    #[test]
    fn sorted_credentials_and_rules_keep_repeated_observations_linked() {
        let log = log(vec![
            event("rule=10 uid=10 gid=10 auid=10 dec=deny exe=/a : path=/same"),
            event("uid=2,99 gid=2,16 auid=2 dec=allow exe=/a : path=/same rule=2"),
        ]);
        let mut rows = log.records();
        for column in [Column::Rule, Column::User, Column::Group, Column::Login] {
            assert_eq!(rows[0].compare(&rows[1], column), Ordering::Greater);
        }
        rows.sort_by(|a, b| a.compare(b, Column::Rule));
        assert_eq!(rows[0].cell(Column::Rule), "2");
        let info = log.evidence(rows[0].index, &TrustIndex::default()).unwrap();
        assert!(info.contains("dec=allow"));
        assert!(info.contains("The logged rule could not be verified against the current policy."));
        assert!(log.rule_link(rows[0].index).is_none());
    }

    #[test]
    fn evidence_keeps_logged_trust_and_rechecks_current_inventory() {
        let mut item = event("rule=0 dec=no-opinion perm=open exe=/a trust=0 : path=/x trust=1");
        item.permissive = Some(true);
        item.raw = "first\nsecond\u{2028}third".into();
        item.subject.push(("tag".into(), "one".into()));
        item.subject.push(("tag".into(), "two".into()));
        let log = log(vec![item]);
        let mut inventory = TrustIndex::default();
        assert!(log
            .evidence(0, &inventory)
            .unwrap()
            .contains("logged untrusted   ·   current inventory no match (unknown)"));
        inventory.0.insert(
            "/a".into(),
            FileTrust {
                source: TrustSource::System,
                status: TrustStatus::Trusted,
            },
        );
        inventory.0.insert(
            "/x".into(),
            FileTrust {
                source: TrustSource::Ancillary,
                status: TrustStatus::Discrepancy,
            },
        );
        let info = log.evidence(0, &inventory).unwrap();
        for phrase in [
            "Permissive mode.",
            "No opinion recorded.",
            "Rule zero does not identify a policy rule.",
            "logged untrusted   ·   current inventory system (verified)",
            "logged trusted   ·   current inventory ancillary (discrepancy)",
            "tag=one   tag=two",
            r"first\nsecond\u2028third",
        ] {
            assert!(info.contains(phrase), "{phrase} missing from {info}");
        }
    }

    #[test]
    fn escape_nonprinting_codepoints_before_passing_text_to_glib() {
        assert_eq!(
            text("你好\t🙂\0\u{a0}\u{202e}\u{f0001}"),
            r"你好\t🙂\x00\xa0\u202e\U000f0001"
        );
        assert_eq!(text("<tag> & 'quoted'"), "<tag> & 'quoted'");
    }
}
