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

//! A pending change to the system, replacing `changeset_wrapper.py`.
//!
//! Serialization lives in `crate::session::format`; running the apply off the
//! main thread lives in `crate::operations::apply_changesets`.

use fapolicy_daemon::conf::ops::Changeset as DaemonConfigChanges;
use fapolicy_rules::ops::Changeset as RuleChanges;
use fapolicy_trust::filter::ops::Changeset as TrustFilterChanges;
use fapolicy_trust::ops::Changeset as BackendChanges;

use super::SystemState;

/// The backend's path map cannot represent repeated operations or destinations.
/// Keep the ordered input until we are ready to apply it to an immutable snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustActionKind {
    Add,
    Del,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustEdit {
    pub path: String,
    pub action: TrustActionKind,
    /// None delegates source resolution. An empty name selects the primary file.
    pub destination: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustChanges(Vec<TrustEdit>);

impl TrustChanges {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_edits(edits: Vec<TrustEdit>) -> Self {
        Self(edits)
    }

    pub fn edits(&self) -> &[TrustEdit] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn push(&mut self, path: &str, action: TrustActionKind, destination: Option<&str>) {
        self.0.push(TrustEdit {
            path: path.to_owned(),
            action,
            destination: destination.map(str::to_owned),
        });
    }

    pub fn add(&mut self, path: &str) {
        self.push(path, TrustActionKind::Add, None);
    }

    pub fn del(&mut self, path: &str) {
        self.push(path, TrustActionKind::Del, None);
    }

    pub fn add_to(&mut self, path: &str, destination: &str) {
        self.push(path, TrustActionKind::Add, Some(destination));
    }

    pub fn del_from(&mut self, path: &str, destination: &str) {
        self.push(path, TrustActionKind::Del, Some(destination));
    }

    fn backend(&self) -> BackendChanges {
        let mut changes = BackendChanges::new();
        for edit in self.edits() {
            match (edit.action, edit.destination.as_deref()) {
                (TrustActionKind::Add, None) => changes.add(&edit.path),
                (TrustActionKind::Del, None) => changes.del(&edit.path),
                (TrustActionKind::Add, Some(name)) => changes.add_to(&edit.path, name),
                (TrustActionKind::Del, Some(name)) => changes.del_from(&edit.path, name),
            }
        }
        changes
    }
}

#[derive(Debug, Clone)]
pub enum Changeset {
    Trust(TrustChanges),
    Rules(RuleChanges),
    DaemonConfig(DaemonConfigChanges),
    TrustFilter(TrustFilterChanges),
}

impl Changeset {
    /// Apply on a worker. A failed source check or file read abandons the
    /// candidate before the store or its pending changes are updated.
    pub fn apply_to(&self, system: &SystemState) -> Result<SystemState, String> {
        match self {
            Changeset::Trust(cs) => {
                let errors = fapolicy_app::sys::trust_source_errors(system);
                if !cs.is_empty() && !errors.is_empty() {
                    return Err(errors.join("\n"));
                }
                system
                    .try_apply_trust_changes(cs.backend())
                    .map_err(|e| e.to_string())
            }
            Changeset::Rules(cs) => Ok(system.apply_rule_changes(cs.clone())),
            Changeset::DaemonConfig(cs) => Ok(system.apply_config_changes(cs.clone())),
            Changeset::TrustFilter(cs) => Ok(system.apply_trust_filter_changes(cs.clone())),
        }
    }
}
