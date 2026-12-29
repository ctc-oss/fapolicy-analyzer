/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::{BTreeSet, HashMap};

use pyo3::prelude::*;

use fapolicy_analyzer::events::analysis::{analyze_filtered, Analysis, ObjAnalysis, SubjAnalysis};
use fapolicy_analyzer::events::db::DB as EventDB;
use fapolicy_analyzer::events::event::{Event, Perspective};
use fapolicy_analyzer::events::read::Import;
use fapolicy_trust::db::DB as TrustDB;

/// An Event parsed from a fapolicyd log
#[pyclass(module = "log", name = "Event", skip_from_py_object)]
#[derive(Clone, Debug)]
pub struct PyEvent {
    rs: Analysis,
    linked_rule_id: Option<usize>,
    selected_uid: Option<u32>,
    selected_gid: Option<u32>,
}
impl From<Analysis> for PyEvent {
    fn from(rs: Analysis) -> Self {
        Self {
            rs,
            linked_rule_id: None,
            selected_uid: None,
            selected_gid: None,
        }
    }
}
impl From<PyEvent> for Analysis {
    fn from(py: PyEvent) -> Self {
        py.rs
    }
}

fn logged_trust(value: Option<&str>) -> Option<bool> {
    match value {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

fn partial(event: &Event) -> bool {
    event.field("incomplete").is_some()
        || event.field("dec").is_none()
        || event.field("perm").is_none_or(|p| p == "?")
        || event.exe().is_none()
        || event.path().is_none()
        || event.rule_id().is_none()
}

#[pymethods]
impl PyEvent {
    /// Selected credential or first observed UID. A login ID is independent.
    #[getter]
    fn uid(&self) -> Option<u32> {
        self.selected_uid.or_else(|| self.uids().first().copied())
    }

    #[getter]
    fn uids(&self) -> Vec<u32> {
        self.rs.event.uids()
    }

    #[getter]
    fn gid(&self) -> Option<u32> {
        self.selected_gid.or_else(|| self.gids().first().copied())
    }

    #[getter]
    fn gids(&self) -> Vec<u32> {
        self.rs.event.gids()
    }

    /// Includes the unset login ID 4294967295 if supplied.
    #[getter]
    fn auid(&self) -> Option<u32> {
        self.rs.event.field("auid")?.parse().ok()
    }

    #[getter]
    fn sessionid(&self) -> Option<u32> {
        self.rs.event.field("sessionid")?.parse().ok()
    }

    #[getter]
    fn pid(&self) -> Option<i32> {
        self.rs.event.field("pid")?.parse().ok()
    }

    #[getter]
    fn decision(&self) -> Option<&str> {
        self.rs.event.field("dec")
    }

    #[getter]
    fn fields(&self) -> HashMap<String, String> {
        self.rs.event.subject.iter().cloned().collect()
    }

    #[getter]
    fn object_fields(&self) -> HashMap<String, String> {
        self.rs.event.object.iter().cloned().collect()
    }

    #[getter]
    fn raw(&self) -> &str {
        &self.rs.event.raw
    }

    #[getter]
    fn timestamp(&self) -> Option<&str> {
        self.rs.event.timestamp.as_deref()
    }

    #[getter]
    fn partial(&self) -> bool {
        partial(&self.rs.event)
    }

    /// Displayed rule ID after checking the logged policy and ordinal.
    #[getter]
    fn linked_rule_id(&self) -> Option<usize> {
        self.linked_rule_id
    }

    #[getter]
    fn policy_identity(&self) -> Option<&str> {
        self.rs.event.policy_identity.as_deref()
    }

    #[getter]
    fn permissive(&self) -> Option<bool> {
        self.rs.event.permissive
    }

    /// The fapolicyd subject parsed from the log event
    #[getter]
    fn subject(&self) -> PySubject {
        PySubject {
            rs: self.rs.subject.clone(),
            logged_trust: logged_trust(self.rs.event.field("trust")),
        }
    }

    /// The fapolicyd object parsed from the log event
    #[getter]
    fn object(&self) -> PyObject {
        PyObject {
            rs: self.rs.object.clone(),
            logged_trust: logged_trust(self.rs.event.object_field("trust")),
        }
    }

    /// The fapolicyd rule_id parsed from the log event
    #[getter]
    fn rule_id(&self) -> Option<u32> {
        self.rs.event.rule_id()
    }

    fn when(&self) -> Option<i64> {
        self.rs.event.when.map(|t| t.timestamp())
    }
}

/// Subject metadata
#[pyclass(module = "log", name = "Subject", skip_from_py_object)]
#[derive(Clone)]
pub struct PySubject {
    rs: SubjAnalysis,
    #[pyo3(get)]
    logged_trust: Option<bool>,
}

impl From<SubjAnalysis> for PySubject {
    fn from(rs: SubjAnalysis) -> Self {
        Self {
            rs,
            logged_trust: None,
        }
    }
}
impl From<PySubject> for SubjAnalysis {
    fn from(py: PySubject) -> Self {
        py.rs
    }
}

#[pymethods]
impl PySubject {
    /// Path of the subject parsed from the log event
    #[getter]
    fn file(&self) -> String {
        self.rs.file.clone()
    }

    /// Trust source of the log event subject
    #[getter]
    fn trust(&self) -> String {
        self.rs.trust.clone()
    }

    /// Trust status of the log event subject
    #[getter]
    fn trust_status(&self) -> String {
        self.rs.status.clone()
    }

    /// Access status of the log event subject
    #[getter]
    fn access(&self) -> String {
        self.rs.access.clone()
    }
}

/// Object metadata
#[pyclass(module = "log", name = "Object", skip_from_py_object)]
#[derive(Clone)]
pub struct PyObject {
    rs: ObjAnalysis,
    #[pyo3(get)]
    logged_trust: Option<bool>,
}

impl From<ObjAnalysis> for PyObject {
    fn from(rs: ObjAnalysis) -> Self {
        Self {
            rs,
            logged_trust: None,
        }
    }
}
impl From<PyObject> for ObjAnalysis {
    fn from(py: PyObject) -> Self {
        py.rs
    }
}

#[pymethods]
impl PyObject {
    /// Path of the object parsed from the log event
    #[getter]
    fn file(&self) -> String {
        self.rs.file.clone()
    }

    /// Trust source of the log event object
    #[getter]
    fn trust(&self) -> String {
        self.rs.trust.clone()
    }

    /// Trust status of the log event object
    #[getter]
    fn trust_status(&self) -> String {
        self.rs.status.clone()
    }

    /// Access status of the log event object
    #[getter]
    fn access(&self) -> String {
        self.rs.access.clone()
    }

    /// Perm flag from logged event
    #[getter]
    fn perm(&self) -> String {
        self.rs.perm.clone()
    }
}

#[pyclass(module = "log", name = "EventLog", skip_from_py_object)]
#[derive(Clone)]
pub struct PyEventLog {
    pub(crate) rs: EventDB,
    pub(crate) rs_trust: TrustDB,
    #[pyo3(get)]
    rejected: usize,
    #[pyo3(get)]
    ignored: usize,
    #[pyo3(get)]
    diagnostics: Vec<(usize, String)>,
    policy: Option<(String, Vec<usize>)>,
    start: Option<i64>,
    stop: Option<i64>,
}

impl PyEventLog {
    pub(crate) fn new(report: Import, trust: TrustDB) -> Self {
        Self {
            rs: EventDB::from(report.events),
            rejected: report.rejected,
            ignored: report.ignored,
            diagnostics: report.diagnostics,
            rs_trust: trust,
            policy: None,
            start: None,
            stop: None,
        }
    }

    pub(crate) fn with_policy(mut self, digest: String, rules: Vec<usize>) -> Self {
        self.policy = Some((digest, rules));
        self
    }

    fn rule_link(&self, event: &Event) -> Option<usize> {
        let (identity, ids) = self.policy.as_ref()?;
        if event.policy_identity.as_ref()? != identity
            || event.field("reason") == Some("event-build")
            || event.field("dec") == Some("no-opinion")
        {
            return None;
        }
        let index = event.rule_id()?.checked_sub(1)?;
        ids.get(index as usize).copied()
    }

    fn temporal_filter(&self, e: &Event) -> bool {
        match (e.when, self.start, self.stop) {
            (_, None, None) => true,
            (None, _, _) => false,
            (Some(t), Some(begin), None) => t.timestamp() >= begin,
            (Some(t), None, Some(end)) => t.timestamp() <= end,
            (Some(t), Some(begin), Some(end)) => t.timestamp() >= begin && t.timestamp() <= end,
        }
    }
}

#[pymethods]
impl PyEventLog {
    /// Get all subjects from the event log
    fn subjects(&self) -> Vec<String> {
        self.rs
            .iter()
            .filter(|e| self.temporal_filter(e))
            .filter_map(Event::exe)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(String::from)
            .collect()
    }

    fn begin(&mut self, start: Option<i64>) {
        self.start = start;
    }

    fn until(&mut self, stop: Option<i64>) {
        self.stop = stop;
    }

    /// Number of imported observations before any filters.
    #[getter]
    fn imported(&self) -> usize {
        self.rs.len()
    }

    #[getter]
    fn partial(&self) -> usize {
        self.rs.iter().filter(|e| partial(e)).count()
    }

    /// The original record order, including events without any grouping key.
    fn all_events(&self) -> Vec<PyEvent> {
        self.select(Perspective::All)
    }

    fn by_subject(&self, path: &str) -> Vec<PyEvent> {
        self.select(Perspective::Subject(path.to_string()))
    }

    fn by_user(&self, uid: u32) -> Vec<PyEvent> {
        self.select(Perspective::User(uid))
    }

    fn by_group(&self, gid: u32) -> Vec<PyEvent> {
        self.select(Perspective::Group(gid))
    }
}

impl PyEventLog {
    fn select(&self, from: Perspective) -> Vec<PyEvent> {
        let (selected_uid, selected_gid) = match from {
            Perspective::User(id) => (Some(id), None),
            Perspective::Group(id) => (None, Some(id)),
            _ => (None, None),
        };
        analyze_filtered(&self.rs, from, &self.rs_trust, |e| self.temporal_filter(e))
            .into_iter()
            .map(|rs| PyEvent {
                linked_rule_id: self.rule_link(&rs.event),
                rs,
                selected_uid,
                selected_gid,
            })
            .collect()
    }
}

pub fn init_module(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyEvent>()?;
    m.add_class::<PySubject>()?;
    m.add_class::<PyObject>()?;
    m.add_class::<PyEventLog>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    const TEST_PATH: &str = "/bin/bash";

    fn log(text: &str) -> PyEventLog {
        let report = Import {
            events: text.lines().map(|s| s.parse().unwrap()).collect(),
            ..Default::default()
        };
        PyEventLog::new(report, Default::default())
    }

    #[test]
    fn count_once_before_and_after_selection() {
        let log = log("rule=4 dec=allow perm=open uid=8,19 gid=23,42 exe=/bin/sh : path=/a\nrule=0 dec=deny perm=open auid=4294967295 exe=/bin/sh : path=/b");
        assert_eq!(log.imported(), 2);
        assert_eq!(log.by_subject("/bin/sh").len(), 2);
        assert_eq!(log.all_events()[1].uid(), None);
        assert_eq!(log.all_events()[1].auid(), Some(u32::MAX));
        assert_eq!(log.by_user(19)[0].uid(), Some(19));
        assert_eq!(log.by_group(42)[0].gid(), Some(42));
        assert_eq!(log.by_user(8)[0].gids(), [23, 42]);
        assert_eq!(log.by_group(23)[0].uids(), [8, 19]);
        assert!(log.by_user(u32::MAX).is_empty());
    }

    #[test]
    fn temporal_filtering() {
        let events = (0..=5)
            .map(|i| Event {
                subject: vec![("exe".into(), TEST_PATH.into())],
                when: DateTime::from_timestamp(i, 0),
                ..Default::default()
            })
            .collect();
        let mut log = PyEventLog::new(
            Import {
                events,
                ..Default::default()
            },
            Default::default(),
        );
        let all = log.imported();
        log.begin(Some(0));
        log.until(Some(5));
        assert_eq!(all, log.by_subject(TEST_PATH).len());

        log.begin(Some(1));
        assert_eq!(all - 1, log.by_subject(TEST_PATH).len());

        log.until(Some(4));
        assert_eq!(all - 2, log.by_subject(TEST_PATH).len());

        log.until(Some(3));
        assert_eq!(all - 3, log.by_subject(TEST_PATH).len());

        log.begin(Some(2));
        assert_eq!(all - 4, log.by_subject(TEST_PATH).len());

        log.begin(None);
        log.until(None);
        assert_eq!(all, log.by_subject(TEST_PATH).len());

        log.until(Some(3));
        assert_eq!(all - 2, log.by_subject(TEST_PATH).len());
    }

    #[test]
    fn preserve_trust_and_match_only_the_right_policy_segment() {
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let digest = "ab".repeat(32);
        let other = "cd".repeat(32);
        let row = "rule=2 dec=deny_log perm=open exe=/bin/sh trust=9 : path=/old trust=1";
        writeln!(
            file,
            "{row}\nRuleset identity: {digest}\nDaemon rules updated\n{row}"
        )
        .unwrap();
        writeln!(
            file,
            "rule=3 dec=deny perm=open exe=/bin/sh : path=/old trust=0"
        )
        .unwrap();
        writeln!(
            file,
            "rule=0 dec=no-opinion perm=open exe=/bin/sh : path=/old trust=9"
        )
        .unwrap();
        writeln!(
            file,
            "Ruleset identity: {other}\n{row}\ndec=deny reason=event-build"
        )
        .unwrap();
        let report =
            fapolicy_analyzer::events::read::import_debug(file.path().to_str().unwrap()).unwrap();
        let log = PyEventLog::new(report, Default::default()).with_policy(digest, vec![1, 7]);
        let events = log.all_events();
        assert_eq!(events.len(), 6);
        assert_eq!(
            events.iter().map(|e| e.linked_rule_id).collect::<Vec<_>>(),
            [None, Some(7), None, None, None, None]
        );
        assert_eq!(events[1].decision(), Some("deny_log"));
        assert_eq!(events[1].subject().logged_trust, None);
        assert_eq!(events[1].object().logged_trust, Some(true));
        assert_eq!(events[1].object().trust(), "U");
        assert_eq!(events[2].object().logged_trust, Some(false));
        assert_eq!(events[3].object().access(), "F");
        assert_eq!(events[3].object().logged_trust, None);
        assert_eq!(events[5].subject().file(), "");
        assert_eq!(events[5].object().trust(), "?");
        assert_eq!(events[5].object().access(), "D");
        assert_eq!(events[5].fields()["reason"], "event-build");
    }
}
