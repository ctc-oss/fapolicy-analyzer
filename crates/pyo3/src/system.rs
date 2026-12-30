/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use pyo3::prelude::*;
use pyo3::{exceptions, PyResult};
use similar::{ChangeTag, TextDiff};

use fapolicy_analyzer::events;
use fapolicy_analyzer::events::read::Import;
use fapolicy_app::app::State;
use fapolicy_app::cfg;
use fapolicy_app::sys;
use fapolicy_rules::db::Location;
use fapolicy_util::sha::sha256_digest;

use crate::acl::{PyGroup, PyUser};
use crate::analysis::PyEventLog;
use crate::daemon::PyConfigInfo;
use crate::rules::PyRule;
use crate::trust;
use crate::{daemon, rules};

use super::trust::{PyFilterChangeset, PyFilterInfo, PyTrust};

#[pyclass(module = "app", name = "System", from_py_object)]
#[derive(Clone)]
/// An immutable view of host system state.
/// This only a container for state, it has to be applied to the host system.
pub struct PySystem {
    pub(crate) rs: State,
}
impl From<State> for PySystem {
    fn from(rs: State) -> Self {
        Self { rs }
    }
}
impl From<PySystem> for State {
    fn from(py: PySystem) -> Self {
        py.rs
    }
}

impl PySystem {
    /// Publish changed resources and resume the daemon if it was active.
    pub fn deploy(&self) -> PyResult<()> {
        log::debug!("deploy");
        daemon::deploy(self, false)
    }

    /// Update the host system with this state of this System
    pub fn deploy_only(&self) -> PyResult<()> {
        log::debug!("deploy_only");
        sys::deploy_app_state(&self.rs)
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
    }
    fn event_log(&self, report: Import) -> PyEventLog {
        let linkable = report.events.iter().any(|e| e.policy_identity.is_some());
        let log = PyEventLog::new(report, self.rs.trust_db.clone());
        if !linkable || self.rs.rules_db.validation_error().is_some() {
            return log;
        }
        // The editor shows the in-memory rules. Link only ordinals mapped
        // to real rules in those exact bytes. A set or comment has no ID.
        match (rule_identity(self), self.rs.rules_db.locations()) {
            (Ok(digest), Ok(map)) => log.with_policy(
                digest,
                map.into_iter().filter_map(|(_, _, _, id)| id).collect(),
            ),
            _ => log,
        }
    }
}

#[pymethods]
impl PySystem {
    /// Create a new uninitialized System
    /// This returns a result object that will be an error if initialization fails,
    /// allowing the member accessors on the System to return non-result objects.
    #[new]
    fn new(py: Python) -> PyResult<PySystem> {
        py.detach(|| {
            let conf = cfg::All::load()
                .map_err(|e| exceptions::PyRuntimeError::new_err(format!("{e:?}")))?;
            match State::load(&conf) {
                Ok(state) => Ok(state.into()),
                Err(e) => Err(exceptions::PyRuntimeError::new_err(format!("{e:?}"))),
            }
        })
    }

    /// All published records from the active LMDB generation, including
    /// file-backed records and diagnostics. Edits do not change this view.
    fn system_trust(&self) -> Vec<PyTrust> {
        self.rs
            .trust_db
            .active()
            .iter()
            .cloned()
            .map(Into::into)
            .collect()
    }

    /// Read the daemon publication without replacing the editable sources,
    /// deployment journal or pending changes. Release the borrow before GTK
    /// can deliver a queued disk check on the original System.
    fn refreshed_trust(
        slf: Py<Self>,
        py: Python<'_>,
        previous: PySystem,
    ) -> PyResult<(Self, bool)> {
        let mut snapshot = slf.borrow(py).rs.clone();
        py.detach(move || {
            let confirmed = fapolicy_trust::load::refresh_published(
                std::path::Path::new(&snapshot.config.system.trust_lmdb_path),
                &mut snapshot.trust_db,
                &previous.rs.trust_db,
            )
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))?;
            Ok((snapshot.into(), confirmed))
        })
    }

    /// Editable file sources, including any pending changes.
    fn ancillary_trust(&self) -> Vec<PyTrust> {
        self.rs
            .trust_db
            .editable()
            .filter(|(_, r)| r.is_ancillary())
            .map(|(_, r)| r.clone().into())
            .collect()
    }

    fn trust_directory(&self) -> &str {
        &self.rs.config.system.trust_dir_path
    }

    /// Discovered fragment names, including empty files.
    fn trust_fragments(&self) -> Vec<String> {
        let dir = std::path::Path::new(&self.rs.config.system.trust_dir_path);
        self.rs
            .trust_db
            .source_files()
            .keys()
            .filter_map(|path| path.strip_prefix(dir).ok()?.to_str().map(str::to_owned))
            .collect()
    }

    /// File and line diagnostics that make the ancillary view read-only.
    fn trust_source_errors(&self) -> Vec<String> {
        sys::trust_source_errors(&self.rs)
    }

    /// Apply the changeset to the state of this System, produces a new System
    fn apply_changeset(&self, change: trust::PyChangeset) -> PyResult<PySystem> {
        log::debug!("apply_changeset");
        self.rs
            .try_apply_trust_changes(change.into())
            .map(Into::into)
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    /// Apply the changeset to the state of this System, produces a new System
    fn apply_rule_changes(&self, change: rules::PyChangeset) -> PySystem {
        log::debug!("apply_rule_changes");
        self.rs.apply_rule_changes(change.into()).into()
    }

    /// Apply the changeset to the state of this System, produces a new System
    fn apply_config_changes(&self, change: daemon::PyChangeset) -> PySystem {
        log::debug!("apply_config_changes");
        self.rs.apply_config_changes(change.into()).into()
    }

    /// Apply the changeset to the state of this System, produces a new System
    fn apply_trust_filter_changes(&self, change: PyFilterChangeset) -> PySystem {
        log::debug!("apply_trust_filter_changes");
        self.rs.apply_trust_filter_changes(change.into()).into()
    }

    fn pending_resources(&self) -> PyResult<Vec<&'static str>> {
        sys::pending_resources(&self.rs)
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    fn rules_publication_warning(&self) -> PyResult<Option<String>> {
        sys::rules_publication_warning(&self.rs)
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    /// Validate editor changes and list only resources that would be written.
    fn deployment_plan(slf: Py<Self>, py: Python<'_>) -> PyResult<Vec<&'static str>> {
        // The GTK thread can merge trust checks while the worker waits.
        // Release the PyO3 borrow before detaching. A snapshot keeps the
        // same publication journal but has its own verification statuses.
        let snapshot = slf.borrow(py).rs.clone();
        py.detach(|| sys::deployment_plan(&snapshot))
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    /// Publish changed resources and resume the daemon if it was active.
    #[pyo3(name = "deploy")]
    fn py_deploy(slf: Py<Self>, py: Python<'_>) -> PyResult<()> {
        let snapshot = slf.borrow(py).clone();
        py.detach(|| snapshot.deploy())
    }

    /// Publish without restarting the service.
    #[pyo3(name = "deploy_only")]
    fn py_deploy_only(slf: Py<Self>, py: Python<'_>) -> PyResult<()> {
        let snapshot = slf.borrow(py).clone();
        py.detach(|| snapshot.deploy_only())
    }

    /// Check policy files against their last observed or published snapshots.
    fn is_stale(&self) -> bool {
        sys::is_stale(&self.rs)
    }

    /// Load a list of system users
    fn users(&self) -> Vec<PyUser> {
        log::debug!("users");
        self.rs.users.iter().map(|u| u.clone().into()).collect()
    }

    /// Load a list of system groups
    fn groups(&self) -> Vec<PyGroup> {
        log::debug!("groups");
        self.rs.groups.iter().map(|g| g.clone().into()).collect()
    }

    /// Parse events from debug mode log at the specified path
    fn load_debuglog(&self, log: &str) -> PyResult<PyEventLog> {
        log::debug!("load_debuglog");
        let xs = events::read::import_debug(log)
            .map_err(|e| exceptions::PyRuntimeError::new_err(format!("{e:?}")))?;
        Ok(self.event_log(xs))
    }

    /// Parse events from syslog at the specified path
    #[pyo3(signature = (path=None))]
    fn load_syslog(&self, path: Option<&str>) -> PyResult<PyEventLog> {
        log::debug!("load_syslog");
        let xs =
            events::read::import_syslog(path.unwrap_or(&self.rs.config.system.syslog_file_path))
                .map_err(|e| exceptions::PyRuntimeError::new_err(format!("{e:?}")))?;
        Ok(self.event_log(xs))
    }

    /// Read linked FANOTIFY decisions from system logs or an audit file.
    #[pyo3(signature = (path=None))]
    fn load_auditlog(&self, path: Option<String>) -> PyResult<PyEventLog> {
        log::debug!("load_auditlog");
        let report = events::audit::import(path)
            .map_err(|e| exceptions::PyRuntimeError::new_err(format!("{e:?}")))?;
        Ok(self.event_log(report))
    }

    /// Reuse the target version observed at load time without running a
    /// subprocess while the user types. No CLI options are inferred here.
    fn rule_capabilities(&self) -> crate::features::PyDaemonCapabilities {
        crate::features::PyDaemonCapabilities {
            rs: fapolicy_daemon::version::Capabilities::offline(self.rs.daemon_version.clone()),
            workers: None,
        }
    }

    fn rules(&self) -> Vec<PyRule> {
        log::debug!("rules");
        rules::to_vec(&self.rs.rules_db)
    }

    /// Exact preview bytes for the selected version and source layout.
    fn compiled_rules<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, pyo3::types::PyBytes>> {
        Ok(pyo3::types::PyBytes::new(py, &self.rs.rules_db.compiled()?))
    }

    /// Compiled line, fragment, physical line and optional rule ID.
    fn rule_locations(&self) -> PyResult<Vec<Location>> {
        Ok(self.rs.rules_db.locations()?)
    }

    /// Hash the installed file independently of the in-memory draft.
    fn installed_rule_identity(&self) -> PyResult<Option<String>> {
        let path = self.rs.rules_db.installed_path();
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => (),
            Ok(_) => {
                return Err(exceptions::PyRuntimeError::new_err(
                    "Unsafe active rule file",
                ))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        sha256_digest(std::fs::File::open(path)?)
            .map(Some)
            .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
    }

    fn rules_text(&self) -> String {
        log::debug!("rules_text");
        rules::to_text(&self.rs.rules_db)
    }

    fn config_text(&self) -> String {
        log::debug!("config_text");
        daemon::conf_to_text(&self.rs.daemon_config)
    }

    fn trust_filter_path(&self) -> &str {
        &self.rs.config.system.trust_filter_conf_path
    }

    fn trust_filter_text(&self) -> String {
        log::debug!("trust_filter_text");
        trust::filter_to_text(&self.rs.trust_filter_config)
    }

    fn config_info(&self) -> Vec<PyConfigInfo> {
        log::debug!("config_info");
        daemon::conf_info(&self.rs.daemon_config, self.rs.config_target())
    }

    fn trust_filter_info(&self) -> Vec<PyFilterInfo> {
        log::debug!("trust_filter_info");
        let mut notes = trust::filter_info(&self.rs.trust_filter_config);
        if std::path::Path::new(self.trust_filter_path()).ends_with("rpm-filter.conf") {
            notes.push(PyFilterInfo {
                category: "w".into(),
                message: "Editing the legacy rpm-filter.conf. By default the daemon reads it before fapolicyd-filter.conf.".into(),
            });
        }
        notes
    }

    // we rely on the gil to keep this synced up
    fn merge(&mut self, trust: Vec<PyTrust>) {
        log::trace!("merging {} entries", trust.len());
        for t in trust {
            self.rs.trust_db.merge_status(t.record);
        }
    }
}

#[pyfunction]
fn config_difference(lhs: &PySystem, rhs: &PySystem) -> String {
    log::debug!("config_difference");

    config_diff(&lhs.config_text(), &rhs.config_text())
}

fn config_diff(previous: &str, current: &str) -> String {
    let diff = TextDiff::from_lines(previous, current);
    let mut output = String::new();
    for line in diff.iter_all_changes() {
        output.push(match line.tag() {
            ChangeTag::Delete => '-',
            ChangeTag::Insert => '+',
            ChangeTag::Equal => ' ',
        });
        output.push_str(line.value());
        if line.missing_newline() {
            output.push('\n');
            if line.tag() != ChangeTag::Equal {
                output.push_str("\\ No newline at end of file\n");
            }
        }
    }
    output
}

#[pyfunction]
fn trust_filter_difference(lhs: &PySystem, rhs: &PySystem) -> String {
    config_diff(&lhs.trust_filter_text(), &rhs.trust_filter_text())
}

// todo;; this should become more advanced and be based on rule db rather than text
#[pyfunction]
fn rules_difference(lhs: &PySystem, rhs: &PySystem) -> String {
    log::debug!("rules_difference");

    let ltxt = lhs.rules_text();
    let rtxt = rhs.rules_text();
    let diff = TextDiff::from_lines(&ltxt, &rtxt);

    let mut diff_lines = vec![];
    for line in diff.iter_all_changes() {
        let sign = match line.tag() {
            ChangeTag::Delete => "-",
            ChangeTag::Insert => "+",
            ChangeTag::Equal => " ",
        };
        diff_lines.push(format!("{sign}{line}"));
    }
    diff_lines.join("")
}

/// Creates a [PySystem] that has all trust entries checked against disk
#[pyfunction]
fn checked_system(py: Python) -> PyResult<PySystem> {
    py.detach(|| {
        let conf =
            cfg::All::load().map_err(|e| exceptions::PyRuntimeError::new_err(format!("{e:?}")))?;
        match State::load_checked(&conf) {
            Ok(state) => Ok(state.into()),
            Err(e) => Err(exceptions::PyRuntimeError::new_err(format!("{e:?}"))),
        }
    })
}

/// SHA-256 of the exact candidate, including the generated header for fragments.
#[pyfunction]
pub fn rule_identity(system: &PySystem) -> PyResult<String> {
    sha256_digest(system.rs.rules_db.compiled()?.as_slice())
        .map_err(|e| exceptions::PyRuntimeError::new_err(e.to_string()))
}

pub fn init_module(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PySystem>()?;
    m.add_function(wrap_pyfunction!(config_difference, m)?)?;
    m.add_function(wrap_pyfunction!(rules_difference, m)?)?;
    m.add_function(wrap_pyfunction!(trust_filter_difference, m)?)?;
    m.add_function(wrap_pyfunction!(checked_system, m)?)?;
    m.add_function(wrap_pyfunction!(rule_identity, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn candidate_hash_includes_the_generated_header() {
        let mut state = super::State::empty(&super::cfg::All::default());
        state.rules_db =
            fapolicy_rules::read::deserialize_rules_db("# comment\nallow perm=any all : all")
                .unwrap();
        let system = super::PySystem::from(state);
        assert_eq!(
            super::rule_identity(&system).unwrap(),
            "70ac52df3dad0d383d83ca483f3dda307e6169f0400e94d649e0ac4da5fed991"
        );
    }

    #[test]
    fn configuration_diff_preserves_formatting_and_marks_a_missing_line_ending() {
        assert_eq!(
            super::config_diff("\n# header  \nuid = root\n", "\n# header  \nuid = root"),
            " \n # header  \n-uid = root\n+uid = root\n\\ No newline at end of file\n"
        );
    }
}
