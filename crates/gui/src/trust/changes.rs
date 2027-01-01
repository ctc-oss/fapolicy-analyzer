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

//! Pending (undeployed) ancillary trust changes, for the "Changes" column.
//! Replaces `AncillaryTrustFileList._changesets_to_map`.

use std::collections::{BTreeMap, BTreeSet};

use fapolicy_trust::ops::get_path_action_map;

use crate::store::Changeset;

/// What a pending changeset will do to a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeMark {
    Add,
    Delete,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingTrustChanges {
    pub added: BTreeSet<String>,
    pub deleted: BTreeSet<String>,
}

impl PendingTrustChanges {
    /// Collapse the trust changesets in order; the last action for a path wins.
    pub fn from_changesets(changesets: &[Changeset]) -> PendingTrustChanges {
        let mut last: BTreeMap<String, ChangeMark> = BTreeMap::new();
        for changeset in changesets {
            let Changeset::Trust(trust) = changeset else {
                continue;
            };
            for (path, action) in get_path_action_map(trust) {
                // "Ins" (insert with known size/hash) is an add as far as the list goes
                let mark = if action == "Del" {
                    ChangeMark::Delete
                } else {
                    ChangeMark::Add
                };
                last.insert(path, mark);
            }
        }

        let mut pending = PendingTrustChanges::default();
        for (path, mark) in last {
            match mark {
                ChangeMark::Add => pending.added.insert(path),
                ChangeMark::Delete => pending.deleted.insert(path),
            };
        }
        pending
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.deleted.is_empty()
    }

    pub fn mark(&self, path: &str) -> Option<ChangeMark> {
        if self.added.contains(path) {
            Some(ChangeMark::Add)
        } else if self.deleted.contains(path) {
            Some(ChangeMark::Delete)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use fapolicy_trust::ops::Changeset as TrustChanges;

    use super::*;

    fn trust(ops: &[(&str, ChangeMark)]) -> Changeset {
        let mut cs = TrustChanges::new();
        for (path, mark) in ops {
            match mark {
                ChangeMark::Add => cs.add(path),
                ChangeMark::Delete => cs.del(path),
            }
        }
        Changeset::Trust(cs)
    }

    #[test]
    fn last_change_wins_across_changesets() {
        let pending = PendingTrustChanges::from_changesets(&[
            trust(&[("/a", ChangeMark::Add), ("/b", ChangeMark::Add)]),
            trust(&[("/a", ChangeMark::Delete)]),
            trust(&[("/c", ChangeMark::Delete)]),
            trust(&[("/c", ChangeMark::Add)]),
        ]);
        assert_eq!(pending.mark("/a"), Some(ChangeMark::Delete));
        assert_eq!(pending.mark("/b"), Some(ChangeMark::Add));
        assert_eq!(pending.mark("/c"), Some(ChangeMark::Add));
        assert_eq!(pending.mark("/d"), None);
    }

    #[test]
    fn non_trust_changesets_are_ignored() {
        let pending = PendingTrustChanges::from_changesets(&[Changeset::Rules(Default::default())]);
        assert!(pending.is_empty());
    }
}
