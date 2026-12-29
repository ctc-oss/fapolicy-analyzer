/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::collections::{BTreeSet, HashMap};

use pyo3::prelude::*;

use fapolicy_analyzer::events::analysis::{analyze, Analysis, ObjAnalysis, SubjAnalysis};
use fapolicy_analyzer::events::db::DB as EventDB;
use fapolicy_analyzer::events::event::{Event, Perspective};
use fapolicy_analyzer::events::read::Import;
use fapolicy_trust::db::DB as TrustDB;

/// An Event parsed from a fapolicyd log
#[pyclass(module = "log", name = "Event", skip_from_py_object)]
#[derive(Clone, Debug)]
pub struct PyEvent {
    rs: Analysis,
    selected_uid: Option<u32>,
    selected_gid: Option<u32>,
}
impl From<Analysis> for PyEvent {
    fn from(rs: Analysis) -> Self {
        Self {
            rs,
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

    /// The fapolicyd subject parsed from the log event
    #[getter]
    fn subject(&self) -> PySubject {
        self.rs.subject.clone().into()
    }

    /// The fapolicyd object parsed from the log event
    #[getter]
    fn object(&self) -> PyObject {
        self.rs.object.clone().into()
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
}

impl From<SubjAnalysis> for PySubject {
    fn from(rs: SubjAnalysis) -> Self {
        Self { rs }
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
}

impl From<ObjAnalysis> for PyObject {
    fn from(rs: ObjAnalysis) -> Self {
        Self { rs }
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
            start: None,
            stop: None,
        }
    }

    fn temporal_filter(&self, e: &PyEvent) -> bool {
        match (e.rs.event.when, self.start, self.stop) {
            (None, _, _) | (_, None, None) => true,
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
        analyze(&self.rs, from, &self.rs_trust)
            .into_iter()
            .map(|rs| PyEvent {
                rs,
                selected_uid,
                selected_gid,
            })
            .filter(|e| self.temporal_filter(e))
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
}
