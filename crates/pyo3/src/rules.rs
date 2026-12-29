/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use pyo3::exceptions;
use pyo3::prelude::*;

use crate::features::PyDaemonCapabilities;
use fapolicy_daemon::fapolicyd::Version;
use fapolicy_rules::db::DB;
use fapolicy_rules::error::Error::{MalformedFileMarker, ZeroRulesDefined};
use fapolicy_rules::ops::Changeset;
use fapolicy_rules::read::deserialize_rules_db;
use fapolicy_rules::{Target, DEFAULT_TARGET};

#[pyclass(module = "rules", name = "Rule", skip_from_py_object)]
#[derive(Clone)]
pub struct PyRule {
    pub id: usize,
    pub text: String,
    pub origin: String,
    pub info: Vec<PyRuleInfo>,
    pub valid: bool,
}

impl PyRule {
    pub fn new(
        id: usize,
        text: String,
        origin: String,
        info: Vec<(String, String)>,
        valid: bool,
    ) -> Self {
        let info = info
            .iter()
            .map(|(c, m)| PyRuleInfo {
                category: c.clone(),
                message: m.clone(),
            })
            .collect();

        Self {
            id,
            text,
            origin,
            info,
            valid,
        }
    }
}

#[pymethods]
impl PyRule {
    #[getter]
    fn get_id(&self) -> usize {
        self.id
    }

    #[getter]
    fn get_text(&self) -> String {
        self.text.clone()
    }

    #[getter]
    fn get_origin(&self) -> String {
        self.origin.clone()
    }

    #[getter]
    fn get_info(&self) -> Vec<PyRuleInfo> {
        self.info.clone()
    }

    #[getter]
    fn is_valid(&self) -> bool {
        self.valid
    }

    fn __str__(&self) -> PyResult<String> {
        Ok(format!("{}: {}", self.id, self.text))
    }

    fn __repr__(&self) -> PyResult<String> {
        Ok(format!("{}: {}", self.id, self.text))
    }
}

#[pyclass(module = "rules", name = "Info", skip_from_py_object)]
#[derive(Clone)]
pub struct PyRuleInfo {
    pub category: String,
    pub message: String,
}

#[pymethods]
impl PyRuleInfo {
    #[getter]
    fn get_category(&self) -> String {
        self.category.clone()
    }

    #[getter]
    fn get_message(&self) -> String {
        self.message.clone()
    }
}

/// A mutable collection of rule changes
#[pyclass(module = "rules", name = "RuleChangeset", from_py_object)]
#[derive(Default, Clone)]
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

#[pymethods]
impl PyChangeset {
    #[new]
    pub fn new() -> Self {
        PyChangeset::default()
    }

    pub fn get(&self) -> Vec<PyRule> {
        self.rules()
    }

    pub fn rules(&self) -> Vec<PyRule> {
        to_vec(self.rs.get())
    }

    pub fn set_capabilities(&mut self, capabilities: &PyDaemonCapabilities) {
        self.rs.set_target(target(capabilities));
    }

    pub fn validation_error(&self) -> Option<String> {
        self.rs.get().validation_error()
    }

    pub fn effective_set(&self, name: &str) -> Option<Vec<String>> {
        self.rs
            .get()
            .effective_set(name)
            .map(|set| set.values.clone())
    }

    pub fn parse(&mut self, text: &str) -> PyResult<()> {
        match self.rs.set(text) {
            Ok(_) => Ok(()),
            Err(MalformedFileMarker(lnum, txt)) => Err(exceptions::PyRuntimeError::new_err(
                format!("{lnum}:malformed-file-marker:{txt}"),
            )),
            Err(ZeroRulesDefined) => Err(exceptions::PyRuntimeError::new_err(
                ZeroRulesDefined.to_string(),
            )),
            Err(e) => Err(exceptions::PyRuntimeError::new_err(format!("{e:?}"))),
        }
    }

    pub fn text(&self) -> Option<&str> {
        self.rs.src().map(|s| &**s)
    }
}

fn target(capabilities: &PyDaemonCapabilities) -> Target {
    match capabilities.rs.version {
        Version::Release {
            major,
            minor,
            patch,
        } => (major, minor, patch),
        Version::Unknown => DEFAULT_TARGET,
    }
}

/// Check a rule, a set declaration or a whole editor document in policy order.
#[pyfunction]
#[pyo3(signature = (txt, *, capabilities=None))]
fn rule_text_error_check(txt: &str, capabilities: Option<&PyDaemonCapabilities>) -> Option<String> {
    match deserialize_rules_db(txt) {
        Ok(db) => match capabilities {
            Some(c) => db.validate_for(target(c)).validation_error(),
            None => db.validation_error(),
        },
        Err(error) => Some(error.to_string()),
    }
}

pub(crate) fn to_vec(db: &DB) -> Vec<PyRule> {
    db.rules()
        .iter()
        .map(|e| {
            let (valid, text, info) = if e.valid {
                if let Some(w) = &e.msg {
                    (true, e.text.clone(), vec![("w".to_string(), w.clone())])
                } else {
                    (true, e.text.clone(), vec![])
                }
            } else {
                let err = e.msg.as_deref().unwrap_or("???");
                (
                    false,
                    e.text.clone(),
                    vec![("e".to_string(), err.to_string())],
                )
            };
            PyRule::new(e.id, text, e.origin.clone(), info, valid)
        })
        .collect()
}

pub(crate) fn to_text(db: &DB) -> String {
    db.editor_text()
}

pub fn init_module(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyRule>()?;
    m.add_class::<PyRuleInfo>()?;
    m.add_class::<PyChangeset>()?;
    m.add_function(wrap_pyfunction!(rule_text_error_check, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_daemon::version::Capabilities;

    #[test]
    fn bindings_check_whole_policies_using_the_same_target() {
        let text = "[base.rules]\n%languages=text/plain\n%languages+=text/x-ruby\nallow perm=any all : ftype=%languages";
        let old = PyDaemonCapabilities {
            rs: Capabilities::offline(Version::Release {
                major: 1,
                minor: 6,
                patch: 0,
            }),
            workers: None,
        };
        assert_eq!(rule_text_error_check(text, None), None);
        let mut editor = PyChangeset::new();
        editor.set_capabilities(&old);
        editor.parse(text).unwrap();
        assert_eq!(
            rule_text_error_check(text, Some(&old)),
            editor.validation_error()
        );
        assert!(editor.validation_error().unwrap().contains("base.rules:2:"));
        assert_eq!(editor.effective_set("languages").unwrap(), ["text/plain"]);
    }
}
