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
use fapolicy_trust::ops::Changeset as TrustChanges;

use super::SystemState;

#[derive(Debug, Clone)]
pub enum Changeset {
    Trust(TrustChanges),
    Rules(RuleChanges),
    DaemonConfig(DaemonConfigChanges),
    TrustFilter(TrustFilterChanges),
}

impl Changeset {
    /// The system with this change applied (`apply_to_system` in Python).
    ///
    /// Blocking: trust additions hash files. May panic on I/O errors inside
    /// `fapolicy_trust::ops::Changeset::apply`; callers run it on a worker.
    pub fn apply_to(&self, system: &SystemState) -> SystemState {
        match self {
            Changeset::Trust(cs) => system.apply_trust_changes(cs.clone()),
            Changeset::Rules(cs) => system.apply_rule_changes(cs.clone()),
            Changeset::DaemonConfig(cs) => system.apply_config_changes(cs.clone()),
            Changeset::TrustFilter(cs) => system.apply_trust_filter_changes(cs.clone()),
        }
    }
}
