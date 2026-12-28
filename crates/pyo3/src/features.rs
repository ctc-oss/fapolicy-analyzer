/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::daemon::version_string;
use fapolicy_daemon::cli::SystemRunner;
use fapolicy_daemon::conf::WorkerLimits;
use fapolicy_daemon::fapolicyd::Version;
use fapolicy_daemon::version::{parse_version, Capabilities, Support, TrustFormat, VersionSource};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

fn status(value: Support) -> &'static str {
    match value {
        Support::Supported => "supported",
        Support::Unsupported => "unsupported",
        Support::Unknown => "unknown",
    }
}

/// Read-only observations. Advertised CLI options never grant authorization.
#[pyclass(module = "daemon", name = "DaemonCapabilities", frozen)]
pub struct PyDaemonCapabilities {
    pub(crate) rs: Capabilities,
    pub(crate) workers: Option<WorkerLimits>,
}

#[pymethods]
impl PyDaemonCapabilities {
    #[getter]
    fn version(&self) -> Option<String> {
        version_string(&self.rs.version)
    }

    #[getter]
    fn version_source(&self) -> &'static str {
        match self.rs.version_source {
            VersionSource::Daemon => "daemon",
            VersionSource::Rpm => "rpm",
            VersionSource::Offline => "offline",
            VersionSource::Unknown => "unknown",
        }
    }

    #[getter]
    fn cli_version(&self) -> Option<String> {
        version_string(&self.rs.cli_version)
    }

    #[getter]
    fn cli_version_source(&self) -> &'static str {
        if self.rs.cli_version == Version::Unknown {
            "unknown"
        } else {
            "rpm"
        }
    }

    #[getter]
    fn cli_options(&self) -> Option<Vec<&str>> {
        self.rs
            .cli_options
            .as_ref()
            .map(|flags| flags.iter().map(String::as_str).collect())
    }

    #[getter]
    fn cli_compatibility(&self) -> &'static str {
        status(self.rs.cli_compatibility())
    }

    #[getter]
    fn authorization(&self) -> &'static str {
        if self.rs.cli_access_denied {
            "denied"
        } else {
            "unknown"
        }
    }

    /// Identify the source header independently of the selected target.
    #[staticmethod]
    fn trust_file_format(data: &[u8]) -> &'static str {
        match TrustFormat::detect(data) {
            TrustFormat::V2 => "v2",
            TrustFormat::V3 => "v3",
            TrustFormat::Headerless => "headerless",
            TrustFormat::Unknown => "unknown",
        }
    }

    /// Query a long option such as "--check-rules" without executing it.
    fn cli_support(&self, option: &str) -> &'static str {
        status(self.rs.cli_support(option))
    }
}

/// Probe from a worker thread. Offline targets never consult the local host.
#[pyfunction]
#[pyo3(signature = (*, offline=false, version=None))]
fn fapolicyd_capabilities(
    py: Python,
    offline: bool,
    version: Option<&str>,
) -> PyResult<PyDaemonCapabilities> {
    let rs = match (offline, version) {
        (true, Some(text)) => Capabilities::offline(
            parse_version(text)
                .ok_or_else(|| PyValueError::new_err("invalid fapolicyd version"))?,
        ),
        (true, None) => Capabilities::offline(Version::Unknown),
        (false, Some(_)) => {
            return Err(PyValueError::new_err(
                "an explicit version requires offline=True",
            ))
        }
        (false, None) => py.detach(|| Capabilities::probe(&SystemRunner::default())),
    };
    Ok(PyDaemonCapabilities {
        rs,
        workers: (!offline).then(WorkerLimits::local),
    })
}

/// Indicates whether the audit capability is available on this platform
#[pyfunction]
fn is_audit_available() -> bool {
    cfg!(feature = "audit")
}

/// Indicates whether performance stats are is available on this platform
#[pyfunction]
fn is_stats_available() -> bool {
    cfg!(feature = "stats")
}

pub fn init_module(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyDaemonCapabilities>()?;
    m.add_function(wrap_pyfunction!(fapolicyd_capabilities, m)?)?;
    m.add_function(wrap_pyfunction!(is_audit_available, m)?)?;
    m.add_function(wrap_pyfunction!(is_stats_available, m)?)?;
    Ok(())
}
