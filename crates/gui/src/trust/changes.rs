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
use std::fmt;
use std::path::Path;

use fapolicy_trust::{source::TrustSource, Trust};

use crate::store::{Changeset, SystemState};

/// None is the legacy automatic choice. An explicit empty destination
/// distinguishes the primary source from both fragments and that choice.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TrustTarget {
    pub path: String,
    pub destination: Option<String>,
}

impl fmt::Display for TrustTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path)?;
        if let Some(name) = &self.destination {
            if name.is_empty() {
                write!(f, " ({})", crate::i18n::tr("Primary"))?;
            } else {
                write!(f, " ({name})")?;
            }
        }
        Ok(())
    }
}

/// What a pending changeset will do to one source row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeMark {
    Add,
    Delete,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingTrustChanges {
    pub added: BTreeSet<TrustTarget>,
    pub deleted: BTreeSet<TrustTarget>,
}

/// Compare only editable fields. A checker's status or an LMDB refresh
/// cannot turn an otherwise unchanged source into a pending write.
fn rows<'a>(system: &'a SystemState, path: &str) -> BTreeMap<&'a str, &'a Trust> {
    let dir = Path::new(&system.config.system.trust_dir_path);
    system
        .trust_db
        .editable_for(path)
        .iter()
        .filter_map(|record| {
            let name = match record.source.as_ref()? {
                TrustSource::Ancillary => "",
                TrustSource::DFile(file) => Path::new(file).strip_prefix(dir).ok()?.to_str()?,
                TrustSource::System => return None,
            };
            Some((name, &record.trusted))
        })
        .collect()
}

impl PendingTrustChanges {
    /// The queue records every operation for session replay. The UI displays
    /// the effective changes relative to the checkpoint, including the actual
    /// source chosen by the backend for a legacy path-only operation.
    pub fn between(
        changesets: &[Changeset],
        current: &SystemState,
        previous: &SystemState,
    ) -> Self {
        let mut touched = BTreeSet::new();
        for change in changesets {
            if let Changeset::Trust(trust) = change {
                touched.extend(trust.edits().iter().map(|edit| edit.path.as_str()));
            }
        }
        let mut pending = Self::default();
        for path in touched {
            let target = |source: &str| TrustTarget {
                path: path.to_owned(),
                destination: Some(source.to_owned()),
            };
            let prior = rows(previous, path);
            let draft = rows(current, path);
            for (source, record) in &draft {
                if prior.get(source) != Some(record) {
                    pending.added.insert(target(source));
                }
            }
            for source in prior.keys() {
                if !draft.contains_key(source) {
                    pending.deleted.insert(target(source));
                }
            }
        }
        pending
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.deleted.is_empty()
    }

    pub fn mark(&self, path: &str, destination: Option<&str>) -> Option<ChangeMark> {
        if self.is_empty() {
            return None;
        }
        let target = TrustTarget {
            path: path.to_owned(),
            destination: Some(destination?.to_owned()),
        };
        if self.added.contains(&target) {
            Some(ChangeMark::Add)
        } else if self.deleted.contains(&target) {
            Some(ChangeMark::Delete)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::store::TrustChanges;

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

    fn system(rows: &[(&str, &str, u64)]) -> SystemState {
        let mut system = SystemState::empty(&Default::default());
        system.config.system.trust_dir_path = "/test/trust.d".into();
        for &(path, name, size) in rows {
            let source = if name.is_empty() {
                TrustSource::Ancillary
            } else {
                TrustSource::DFile(format!("/test/trust.d/{name}"))
            };
            system
                .trust_db
                .put_source(fapolicy_trust::db::Rec::from_source(
                    Trust::new(path, size, &"0".repeat(64)),
                    source,
                ));
        }
        system
    }

    #[test]
    fn last_change_wins_across_changesets() {
        let previous = system(&[("/a", "", 1), ("/c", "x.trust", 1)]);
        let draft = system(&[("/b", "", 2), ("/c", "x.trust", 3)]);
        let pending = PendingTrustChanges::between(
            &[
                trust(&[("/a", ChangeMark::Add), ("/b", ChangeMark::Add)]),
                trust(&[("/a", ChangeMark::Delete)]),
                trust(&[("/c", ChangeMark::Delete)]),
                trust(&[("/c", ChangeMark::Add)]),
            ],
            &draft,
            &previous,
        );
        assert_eq!(pending.mark("/a", Some("")), Some(ChangeMark::Delete));
        assert_eq!(pending.mark("/b", Some("")), Some(ChangeMark::Add));
        assert_eq!(pending.mark("/c", Some("x.trust")), Some(ChangeMark::Add));
        assert_eq!(pending.mark("/d", Some("")), None);
    }

    #[test]
    fn non_trust_changesets_are_ignored() {
        let pending = PendingTrustChanges::between(
            &[Changeset::Rules(Default::default())],
            &system(&[("/a", "", 2)]),
            &system(&[]),
        );
        assert!(pending.is_empty());
    }

    #[test]
    fn moving_an_entry_keeps_both_markers() {
        let mut cs = TrustChanges::new();
        cs.del_from("/same", "");
        cs.add_to("/same", "site.trust");
        let previous = system(&[("/same", "", 1), ("/same", "other.trust", 1)]);
        let draft = system(&[("/same", "site.trust", 1), ("/same", "other.trust", 1)]);
        let pending = PendingTrustChanges::between(&[Changeset::Trust(cs)], &draft, &previous);
        assert_eq!(pending.mark("/same", Some("")), Some(ChangeMark::Delete));
        assert_eq!(
            pending.mark("/same", Some("site.trust")),
            Some(ChangeMark::Add)
        );
        assert_eq!(pending.mark("/same", Some("other.trust")), None);
        assert_eq!(pending.mark("/same", None), None);
    }

    #[test]
    fn layered_primary_add_then_delete_leaves_only_fragment_addition() {
        let mut first = TrustChanges::new();
        first.add_to("/same", "");
        first.add_to("/same", "site.trust");
        let mut second = TrustChanges::new();
        second.del_from("/same", "");
        let queue = [Changeset::Trust(first), Changeset::Trust(second)];
        let pending = PendingTrustChanges::between(
            &queue,
            &system(&[("/same", "site.trust", 1)]),
            &system(&[]),
        );
        assert!(pending.deleted.is_empty());
        assert_eq!(
            pending.mark("/same", Some("site.trust")),
            Some(ChangeMark::Add)
        );
        assert_eq!(pending.mark("/same", Some("")), None);
    }

    #[test]
    fn restoring_identical_content_removes_the_marker() {
        let original = system(&[("/same", "site.trust", 1)]);
        let edits = [trust(&[
            ("/same", ChangeMark::Delete),
            ("/same", ChangeMark::Add),
        ])];
        assert!(PendingTrustChanges::between(&edits, &original, &original).is_empty());
    }
}
