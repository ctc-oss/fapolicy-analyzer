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

use std::ops::Range;
use std::sync::Arc;

use similar::ChangeTag;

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
    EditTrust,
    EditRules,
    EditConfig,
    EditFilter,
}

impl Action {
    pub fn label(self) -> String {
        tr(match self {
            Action::AddTrust => "Add Trust",
            Action::DeleteTrust => "Delete Trust",
            Action::EditTrust => "Edit Trust",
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
    /// Label from the Python confirmation dialog.
    pub fn details_title(self) -> String {
        tr(match self {
            Document::Rules => "Rule Details",
            Document::Config => "Config Details",
            Document::Filter => "Filter Details",
        })
    }

    fn resource(self) -> &'static str {
        match self {
            Document::Rules => "rules",
            Document::Config => "configuration",
            Document::Filter => "filter",
        }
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

/// One ordered edit script, shared by the two searchable panes. The prefix
/// marks the operation even when the affected line is empty or starts with
/// another sign, as filter lines often do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextDiff {
    rows: Arc<[(ChangeTag, String)]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Previous,
    New,
}

/// Character offsets for GTK, independent of UTF-8 byte counts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pane {
    pub text: String,
    pub emphasis: Vec<Range<usize>>,
    pub first_change: usize,
}

impl TextDiff {
    /// Use the same ordered line comparison as PyO3's system::text_diff.
    pub fn between(previous: &str, current: &str) -> TextDiff {
        let diff = similar::TextDiff::from_lines(previous, current);
        let rows = diff
            .iter_all_changes()
            .map(|line| {
                let tag = line.tag();
                let sign = match tag {
                    ChangeTag::Insert => '+',
                    ChangeTag::Delete => '-',
                    ChangeTag::Equal => ' ',
                };
                // A GTK text view renders CR, CRLF and LF as identical
                // paragraph breaks. Make the differing terminators visible.
                let text = line.value();
                let rendered = if let Some(body) = text.strip_suffix("\r\n") {
                    format!("{sign}{body}  [CRLF]")
                } else if let Some(body) = text.strip_suffix('\r') {
                    format!("{sign}{body}  [CR]")
                } else if let Some(body) = text.strip_suffix('\n') {
                    format!("{sign}{body}")
                } else if tag != ChangeTag::Equal {
                    format!("{sign}{text}\n\\ No newline at end of file")
                } else {
                    format!("{sign}{text}")
                };
                (tag, rendered)
            })
            .collect();
        Self { rows }
    }

    /// Keep context on both sides. A pure move is otherwise indistinguishable
    /// from a deletion and insertion of the same line at the same position.
    pub fn pane(&self, side: Side, query: &str) -> Pane {
        let exclude = match side {
            Side::Previous => ChangeTag::Insert,
            Side::New => ChangeTag::Delete,
        };
        let mut pane = Pane::default();
        let mut offset = 0;
        let mut first_change = None;
        for (tag, row) in self.rows.iter() {
            if !row.contains(query) {
                continue;
            }
            let changed = *tag != ChangeTag::Equal;
            if changed {
                // Align both panes at the first difference, even when it
                // appears on only one side.
                first_change.get_or_insert(offset);
            }
            if *tag == exclude {
                continue;
            }
            let end = offset + row.chars().count();
            if changed {
                pane.emphasis.push(offset..end);
            }
            pane.text.push_str(row);
            pane.text.push('\n');
            offset = end + 1;
        }
        pane.first_change = first_change.unwrap_or_default();
        pane
    }

    /// "2 additions and 1 removal made" (the Python wording).
    pub fn summary(&self) -> String {
        let count = |tag, one: &str, many: &str| match self
            .rows
            .iter()
            .filter(|(kind, _)| *kind == tag)
            .count()
        {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        };
        let parts: Vec<String> = [
            count(ChangeTag::Insert, "addition", "additions"),
            count(ChangeTag::Delete, "removal", "removals"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if parts.is_empty() {
            tr("Changed")
        } else {
            format!("{} made", parts.join(" and "))
        }
    }
}

/// Everything the confirmation dialog shows.
#[derive(Debug, Clone, Default)]
pub struct DeploySummary {
    pub rows: Vec<ChangeRow>,
    pub diffs: Vec<(Document, TextDiff)>,
}

impl DeploySummary {
    /// Only the backend plan determines what will be written. Session history
    /// can contain canceled edits. A planned resource must remain visible
    /// even if the editor representation hides a difference.
    pub fn new(
        changesets: &[Changeset],
        current: &SystemState,
        previous: &SystemState,
        plan: &[&str],
    ) -> DeploySummary {
        let mut rows = Vec::new();
        if plan.contains(&"trust") {
            let pending = PendingTrustChanges::between(changesets, current, previous);
            for (action, paths) in [
                (Action::AddTrust, pending.added),
                (Action::DeleteTrust, pending.deleted),
            ] {
                rows.extend(paths.into_iter().map(|path| ChangeRow {
                    action,
                    change: path.to_string(),
                }));
            }
            if rows.is_empty() {
                rows.push(ChangeRow {
                    action: Action::EditTrust,
                    change: tr("File trust"),
                });
            }
        }

        let mut diffs = Vec::new();
        for document in [Document::Config, Document::Filter, Document::Rules] {
            if !plan.contains(&document.resource()) {
                continue;
            }
            let diff = TextDiff::between(&document.text(previous), &document.text(current));
            rows.push(ChangeRow {
                action: document.action(),
                change: diff.summary(),
            });
            diffs.push((document, diff));
        }
        DeploySummary { rows, diffs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::TrustChanges;

    #[test]
    fn moved_rules_preserve_first_match_order_in_each_pane_and_search() {
        let allow = "allow perm=open all : path=/etc/hosts";
        let deny = "deny perm=open all : path=/etc/hosts";
        let diff = TextDiff::between(
            &format!("[2-site.rules]\n{allow}\n{deny}\n[10-end.rules]\n"),
            &format!("[2-site.rules]\n{deny}\n{allow}\n[10-end.rules]\n"),
        );
        assert_eq!(diff.summary(), "1 addition and 1 removal made");
        for (side, first, second) in [(Side::Previous, allow, deny), (Side::New, deny, allow)] {
            let pane = diff.pane(side, "");
            assert!(pane.text.starts_with(" [2-site.rules]\n"));
            assert!(pane.text.ends_with(" [10-end.rules]\n"));
            assert_eq!(pane.first_change, " [2-site.rules]\n".len());
            assert_eq!(pane.emphasis.len(), 1);
            let matching = diff.pane(side, "/etc/hosts");
            let lines: Vec<_> = matching.text.lines().map(|line| &line[1..]).collect();
            assert_eq!(lines, [first, second]);
        }
    }

    #[test]
    fn repeated_lines_blank_lines_and_missing_final_lf_are_distinct_edits() {
        let diff = TextDiff::between("# a-b\n\n\nuid = root\n", "# a-b\n# a-b\n\nuid = root");
        assert_eq!(diff.summary(), "2 additions and 2 removals made");
        let old = diff.pane(Side::Previous, "");
        let new = diff.pane(Side::New, "");
        assert!(old.text.contains("\n-\n"));
        assert!(old.text.ends_with("-uid = root\n"));
        assert!(new.text.contains("+# a-b\n"));
        assert!(new
            .text
            .ends_with("+uid = root\n\\ No newline at end of file\n"));
        assert_eq!(new.emphasis.len(), 2);
        assert_eq!(old.emphasis.len(), 2);
    }

    #[test]
    fn signs_whitespace_unicode_and_line_endings_stay_visible() {
        let diff = TextDiff::between("# café\n+ /\t  \r\n", "# café\n+ /\t  \n");
        let old = diff.pane(Side::Previous, "");
        let new = diff.pane(Side::New, "");
        assert_eq!(old.text, " # café\n-+ /\t    [CRLF]\n");
        assert_eq!(new.text, " # café\n++ /\t  \n");
        assert_eq!(new.first_change, 8);
        assert_eq!(new.emphasis.len(), 1);
        assert_eq!(new.emphasis[0], 8..15);
        assert_eq!(diff.summary(), "1 addition and 1 removal made");
    }

    #[test]
    fn summary_wording() {
        assert_eq!(TextDiff::between("", "+ /\n").summary(), "1 addition made");
        assert_eq!(
            TextDiff::between("a\n", "b\nc\n").summary(),
            "2 additions and 1 removal made"
        );
        assert_eq!(
            TextDiff::between("a\nb\nc\n", "").summary(),
            "3 removals made"
        );
    }

    #[test]
    fn plan_limits_the_preview_and_preserves_planned_fallback_rows() {
        let before = SystemState::empty(&Default::default());
        let mut trust = TrustChanges::new();
        trust.add("/tmp/reverted");
        let changes = [Changeset::Trust(trust)];
        let after = TextDoc::Config
            .parse("permissive = 1\n", before.config_target())
            .expect("config")
            .changeset
            .apply_to(&before)
            .expect("apply");

        let preview = |plan: &[&str]| DeploySummary::new(&changes, &after, &before, plan);
        assert!(preview(&[]).rows.is_empty());
        let only_filter = preview(&["filter"]);
        assert_eq!(
            only_filter.rows,
            [ChangeRow {
                action: Action::EditFilter,
                change: "Changed".into()
            }]
        );
        assert_eq!(only_filter.diffs.len(), 1);
        assert_eq!(only_filter.diffs[0].0, Document::Filter);
        let all = preview(&["configuration", "filter", "rules", "trust"]);
        assert_eq!(
            all.rows.iter().map(|row| row.action).collect::<Vec<_>>(),
            [
                Action::EditTrust,
                Action::EditConfig,
                Action::EditFilter,
                Action::EditRules
            ]
        );
        assert_eq!(all.rows[1].change, "1 addition made");
        assert_eq!(all.diffs.len(), 3);
    }

    #[test]
    fn trust_preview_keeps_the_sources_of_a_move_and_omits_canceled_edits() {
        use fapolicy_trust::{db::Rec, source::TrustSource, Trust};

        let state = |source| {
            let mut system = SystemState::empty(&Default::default());
            system.config.system.trust_dir_path = "/test/trust.d".into();
            system.trust_db.put_source(Rec::from_source(
                Trust::new("/same", 1, &"0".repeat(64)),
                source,
            ));
            system
        };
        let before = state(TrustSource::Ancillary);
        let after = state(TrustSource::DFile("/test/trust.d/site.trust".into()));
        let mut trust = TrustChanges::new();
        trust.del_from("/same", "");
        trust.add_to("/same", "site.trust");
        trust.add("/temporary");
        trust.del("/temporary");
        let changes = [Changeset::Trust(trust)];
        let preview = DeploySummary::new(&changes, &after, &before, &["trust"]);
        assert_eq!(preview.rows.len(), 2);
        assert_eq!(preview.rows[0].change, "/same (site.trust)");
        assert_eq!(preview.rows[1].change, "/same (Primary)");
        assert!(preview.diffs.is_empty());
        assert!(DeploySummary::new(&changes, &after, &before, &[])
            .rows
            .is_empty());
    }
}
