/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_daemon::pipe;
use fapolicy_trust::db::Rec;
use fapolicy_trust::filter;
use fapolicy_trust::filter::load::with_error_message;
use fapolicy_trust::filter::ops::Changeset as FilterChangeset;
use fapolicy_trust::filter::Line;
use fapolicy_trust::ops::{get_path_action_map, Changeset};
use fapolicy_trust::stat::{Actual, Status};
use pyo3::exceptions;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use std::collections::HashMap;

/// One trust candidate. A published key can have multiple backend values.
#[pyclass(module = "trust", name = "Trust", from_py_object)]
#[derive(Clone)]
pub struct PyTrust {
    pub(crate) record: Rec,
}

impl From<Rec> for PyTrust {
    fn from(record: Rec) -> Self {
        Self { record }
    }
}

#[pymethods]
impl PyTrust {
    #[getter]
    fn get_path(&self) -> &str {
        &self.record.trusted.path
    }

    #[getter]
    fn get_size(&self) -> u64 {
        self.record.trusted.size
    }

    #[getter]
    fn get_hash(&self) -> &str {
        &self.record.trusted.hash
    }

    /// Digest name as recorded, or None for an unsupported value.
    #[getter]
    fn get_algorithm(&self) -> Option<&'static str> {
        self.record.algorithm()
    }

    #[getter]
    fn get_is_published(&self) -> bool {
        self.record.raw_entry().is_some()
    }

    /// Published backend name or editable file origin.
    #[getter]
    fn get_source(&self) -> &str {
        self.record.origin()
    }

    #[getter]
    fn get_source_id(&self) -> Option<u32> {
        self.record.source_id()
    }

    #[getter]
    fn get_raw_key(&self) -> Option<&[u8]> {
        self.record.raw_entry().map(|(key, _)| key)
    }

    #[getter]
    fn get_raw_value(&self) -> Option<&[u8]> {
        self.record.raw_entry().map(|(_, value)| value)
    }

    #[getter]
    fn get_diagnostic(&self) -> Option<&str> {
        self.record.diagnostic()
    }

    #[getter]
    fn get_is_verifiable(&self) -> bool {
        self.record.is_verifiable()
    }

    #[getter]
    fn get_actual(&self) -> Option<PyActual> {
        match &self.record.status {
            Some(Status::Trusted(_, a) | Status::Discrepancy(_, a)) => Some(a.clone().into()),
            _ => None,
        }
    }

    #[getter]
    fn get_status(&self) -> &'static str {
        match &self.record.status {
            Some(Status::Trusted(..)) => "T",
            Some(Status::Discrepancy(..)) => "D",
            None if !self.record.is_verifiable() => "?",
            None if self.record.msg.is_some() => "E",
            Some(Status::Missing(_)) => "U",
            None => "?",
        }
    }
}

/// A collection of actual metadata about the trusted file
#[pyclass(module = "trust", name = "Actual")]
pub struct PyActual {
    rs: Actual,
}

impl From<Actual> for PyActual {
    fn from(rs: Actual) -> Self {
        Self { rs }
    }
}

impl From<PyActual> for Actual {
    fn from(py: PyActual) -> Self {
        py.rs
    }
}

#[pymethods]
impl PyActual {
    #[getter]
    fn get_size(&self) -> u64 {
        self.rs.size
    }

    #[getter]
    fn get_hash(&self) -> &str {
        &self.rs.hash
    }

    #[getter]
    fn get_last_modified(&self) -> u64 {
        self.rs.last_modified
    }
}

/// A mutable collection of changes
#[pyclass(module = "trust", name = "Changeset", from_py_object)]
#[derive(Clone)]
pub struct PyChangeset {
    rs: Changeset,
}

impl From<Changeset> for PyChangeset {
    fn from(rs: Changeset) -> Self {
        Self { rs }
    }
}

impl From<PyChangeset> for Changeset {
    fn from(py: PyChangeset) -> Self {
        py.rs
    }
}

impl Default for PyChangeset {
    fn default() -> Self {
        Changeset::new().into()
    }
}

impl PyChangeset {
    pub fn add_trust(&mut self, path: &str) {
        self.rs.add(path)
    }
    pub fn del_trust(&mut self, path: &str) {
        self.rs.del(path)
    }
}

#[pymethods]
impl PyChangeset {
    #[new]
    pub fn new() -> Self {
        PyChangeset::default()
    }

    #[pyo3(name = "add_trust", signature = (path, destination=None))]
    fn py_add_trust(&mut self, path: &str, destination: Option<&str>) {
        match destination {
            Some(name) => self.rs.add_to(path, name),
            None => self.add_trust(path),
        }
    }

    #[pyo3(name = "del_trust", signature = (path, destination=None))]
    fn py_del_trust(&mut self, path: &str, destination: Option<&str>) {
        match destination {
            Some(name) => self.rs.del_from(path, name),
            None => self.del_trust(path),
        }
    }

    pub fn len(&self) -> usize {
        self.rs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get_path_action_map(&self) -> HashMap<String, String> {
        get_path_action_map(&self.rs)
    }
}

/// send signal to fapolicyd FIFO pipe to reload the trust database
#[pyfunction]
fn signal_trust_reload() -> PyResult<()> {
    pipe::reload_trust()
        .map_err(|e| PyRuntimeError::new_err(format!("failed to signal trust reload: {e:?}")))
}

/// send signal to fapolicyd FIFO pipe to reload rules
#[pyfunction]
fn signal_rule_reload() -> PyResult<()> {
    pipe::reload_rules()
        .map_err(|e| PyRuntimeError::new_err(format!("failed to signal rules reload: {e:?}")))
}

pub(crate) fn filter_to_text(db: &filter::DB) -> String {
    db.iter()
        .fold(String::new(), |acc, line| format!("{acc}\n{line}"))
        .trim_start()
        .to_owned()
}

#[pyclass(module = "trust", name = "FilterInfo", skip_from_py_object)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PyFilterInfo {
    pub category: String,
    pub message: String,
}

#[pymethods]
impl PyFilterInfo {
    #[getter]
    fn get_category(&self) -> String {
        self.category.clone()
    }

    #[getter]
    fn get_message(&self) -> String {
        self.message.clone()
    }
}

pub(crate) fn filter_info(db: &filter::DB) -> Vec<PyFilterInfo> {
    let e = "e";
    let w = "w";
    db.iter().fold(vec![], |mut acc, line| {
        let info = match line {
            Line::Invalid(s) => Some((e, format!("Invalid: {s}"))),
            Line::Malformed(s) => Some((e, format!("Malformed: {s}"))),
            Line::Duplicate(s) => Some((e, format!("Duplicated: {s}"))),
            Line::ValidWithWarning(_, m) => Some((w, m.to_owned())),
            _ => None,
        };
        if let Some((category, message)) = info {
            acc.push(PyFilterInfo {
                category: category.to_owned(),
                message,
            });
        };
        acc
    })
}

/// A mutable collection of trust filter changes
#[pyclass(module = "trust", name = "TrustFilterChangeset", from_py_object)]
#[derive(Default, Clone)]
pub struct PyFilterChangeset {
    rs: FilterChangeset,
}

impl From<FilterChangeset> for PyFilterChangeset {
    fn from(rs: FilterChangeset) -> Self {
        Self { rs }
    }
}

impl From<PyFilterChangeset> for FilterChangeset {
    fn from(py: PyFilterChangeset) -> Self {
        py.rs
    }
}

#[pymethods]
impl PyFilterChangeset {
    #[new]
    pub fn new() -> Self {
        PyFilterChangeset::default()
    }

    fn parse(&mut self, text: &str) -> PyResult<()> {
        match self.rs.set(text.trim()) {
            Ok(_) => Ok(()),
            Err(e) => Err(exceptions::PyRuntimeError::new_err(format!("{e:?}"))),
        }
    }

    fn text(&self) -> Option<&str> {
        self.rs.src().map(|s| &**s)
    }

    fn filter_info(&self) -> Vec<PyFilterInfo> {
        filter_info(self.rs.get())
    }

    fn is_valid(&self) -> bool {
        self.rs.get().is_valid()
    }
}

#[pyfunction]
fn filter_text_error_check(txt: &str) -> Option<String> {
    with_error_message(txt).err()
}

pub fn init_module(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyChangeset>()?;
    m.add_class::<PyTrust>()?;
    m.add_class::<PyActual>()?;
    m.add_class::<PyFilterChangeset>()?;
    m.add_class::<PyFilterInfo>()?;
    m.add_function(wrap_pyfunction!(filter_text_error_check, m)?)?;
    m.add_function(wrap_pyfunction!(signal_trust_reload, m)?)?;
    m.add_function(wrap_pyfunction!(signal_rule_reload, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_trust::{source::TrustSource, Trust};
    use std::fs;

    #[test]
    fn exposes_actual_values_and_distinct_check_outcomes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("abc");
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let rec = |hash| {
            Rec::from_source(
                Trust::new(file.to_str().unwrap(), 3, hash),
                TrustSource::Ancillary,
            )
        };
        let check = |hash| PyTrust::from(rec(hash).checked());
        let unchecked = PyTrust::from(rec(hash));
        assert_eq!(unchecked.get_status(), "?");
        assert!(unchecked.get_is_verifiable());
        assert!(!unchecked.get_is_published());
        assert_eq!(unchecked.get_source(), "Primary");
        let invalid = check("abc");
        assert_eq!(invalid.get_status(), "?");
        assert!(!invalid.get_is_verifiable());
        assert!(invalid.get_diagnostic().is_some());
        assert!(invalid.get_algorithm().is_none());
        assert_eq!(check(hash).get_status(), "U");
        fs::write(&file, b"abc").unwrap();
        let trusted = check(hash);
        assert_eq!(trusted.get_status(), "T");
        assert_eq!(trusted.get_algorithm(), Some("SHA-256"));
        assert_eq!(trusted.get_actual().unwrap().get_hash(), hash);
        fs::write(&file, []).unwrap();
        let changed = check(hash);
        assert_eq!(changed.get_status(), "D");
        assert_eq!(changed.get_actual().unwrap().get_size(), 0);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let failed = check(hash);
        assert_eq!(failed.get_status(), "E");
        assert!(failed.get_diagnostic().is_some());
        assert!(failed.get_actual().is_none());
    }
}
