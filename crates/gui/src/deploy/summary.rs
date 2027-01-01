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

//! What a deployment will change, for the confirmation dialog. Replaces
//! `__to_path_action_pairs` in confirm_deployment_dialog.py and the
//! `filter_*_diff` helpers of the rules/config/filter difference dialogs.

use std::collections::HashSet;

use crate::i18n::tr;
use crate::store::{Changeset, SystemState};
use crate::textdoc::TextDoc;
use crate::trust::changes::PendingTrustChanges;

/// One row of the confirmation list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    pub action: Action,
    pub change: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    AddTrust,
    DeleteTrust,
    EditRules,
    EditConfig,
    EditFilter,
}

impl Action {
    pub fn label(self) -> String {
        tr(match self {
            Action::AddTrust => "Add Trust",
            Action::DeleteTrust => "Delete Trust",
            Action::EditRules => "Edit Rules",
            Action::EditConfig => "Edit Config",
            Action::EditFilter => "Edit Filter",
        })
    }
}

/// Which text document a [`TextDiff`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Document {
    Rules,
    Config,
    Filter,
}

impl Document {
    /// Title of the details button / window (labels from the Python dialog).
    pub fn details_title(self) -> String {
        tr(match self {
            Document::Rules => "Rule Details",
            Document::Config => "Config Details",
            Document::Filter => "Filter Details",
        })
    }

    fn action(self) -> Action {
        match self {
            Document::Rules => Action::EditRules,
            Document::Config => Action::EditConfig,
            Document::Filter => Action::EditFilter,
        }
    }

    fn text(self, system: &SystemState) -> String {
        match self {
            Document::Rules => crate::rules::rules_text(&system.rules_db),
            Document::Config => TextDoc::Config.text(system),
            Document::Filter => TextDoc::Filter.text(system),
        }
    }
}

/// Lines added and removed between two versions of a document. Lines that only
/// moved are not reported, matching the intent of the Python `filter_*_diff`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl TextDiff {
    pub fn between(previous: &str, current: &str) -> TextDiff {
        let before: HashSet<&str> = previous.lines().collect();
        let after: HashSet<&str> = current.lines().collect();
        let changed = |text: &str, other: &HashSet<&str>| -> Vec<String> {
            text.lines()
                .filter(|line| !line.trim().is_empty() && !other.contains(line))
                .map(str::to_string)
                .collect()
        };
        TextDiff {
            added: changed(current, &before),
            removed: changed(previous, &after),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    /// "2 additions and 1 removal made" (the Python wording).
    pub fn summary(&self) -> String {
        let count = |n: usize, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        };
        let parts: Vec<String> = [
            count(self.added.len(), "addition", "additions"),
            count(self.removed.len(), "removal", "removals"),
        ]
        .into_iter()
        .flatten()
        .collect();
        format!("{} made", parts.join(" and "))
    }
}

/// Everything the confirmation dialog shows.
#[derive(Debug, Clone, Default)]
pub struct DeploySummary {
    pub rows: Vec<ChangeRow>,
    pub diffs: Vec<(Document, TextDiff)>,
}

impl DeploySummary {
    /// Net trust changes from the changesets, plus line diffs of the rules,
    /// daemon config and trust filter between the last deployed state and now.
    pub fn new(
        changesets: &[Changeset],
        current: &SystemState,
        previous: &SystemState,
    ) -> DeploySummary {
        let pending = PendingTrustChanges::between(changesets, current, previous);
        let mut rows: Vec<ChangeRow> = pending
            .added
            .iter()
            .map(|path| ChangeRow {
                action: Action::AddTrust,
                change: path.to_string(),
            })
            .chain(pending.deleted.iter().map(|path| ChangeRow {
                action: Action::DeleteTrust,
                change: path.to_string(),
            }))
            .collect();

        let mut diffs = Vec::new();
        for document in [Document::Rules, Document::Config, Document::Filter] {
            let diff = TextDiff::between(&document.text(previous), &document.text(current));
            if !diff.is_empty() {
                rows.push(ChangeRow {
                    action: document.action(),
                    change: diff.summary(),
                });
                diffs.push((document, diff));
            }
        }
        DeploySummary { rows, diffs }
    }
}

/// Line-oriented config text (`conf_to_text` / `filter_to_text` in fapolicy-pyo3).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_ignores_moved_and_blank_lines() {
        let diff = TextDiff::between("a\nb\nc\n\n", "c\na\nd\n");
        assert_eq!(diff.added, vec!["d"]);
        assert_eq!(diff.removed, vec!["b"]);
        assert!(TextDiff::between("x\ny", "y\nx").is_empty());
    }

    #[test]
    fn summary_wording() {
        let diff = |a: usize, r: usize| TextDiff {
            added: vec![String::new(); a],
            removed: vec![String::new(); r],
        };
        assert_eq!(diff(1, 0).summary(), "1 addition made");
        assert_eq!(diff(2, 1).summary(), "2 additions and 1 removal made");
        assert_eq!(diff(0, 3).summary(), "3 removals made");
    }
}
