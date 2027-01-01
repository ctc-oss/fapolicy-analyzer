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

//! fapolicyd rules model for the rules page, replacing the rules parts of
//! fapolicy-pyo3 (`PyRule`, `to_vec`, `to_text`, `RuleChangeset.parse`,
//! `reload_profiler_rules`). GTK-free.

pub mod highlight;

use std::path::PathBuf;

use fapolicy_rules::db::{Entry, DB as RulesDB};
use fapolicy_rules::ops::Changeset as RuleChanges;
use thiserror::Error;

use crate::store::SystemState;

/// Severity of a rule message (`Info.category`: e, w, i).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub const ALL: [Severity; 3] = [Severity::Error, Severity::Warning, Severity::Info];

    /// The one-letter category the Python UI showed, e.g. "[w] ...".
    pub fn letter(self) -> char {
        match self {
            Severity::Error => 'e',
            Severity::Warning => 'w',
            Severity::Info => 'i',
        }
    }
}

/// One parsed rule with its diagnostics (`PyRule`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleItem {
    pub id: usize,
    pub text: String,
    /// Rules file the rule came from (`[10-test.rules]`).
    pub origin: String,
    pub messages: Vec<(Severity, String)>,
}

impl RuleItem {
    pub fn is_valid(&self) -> bool {
        !self.has(Severity::Error)
    }

    pub fn has(&self, severity: Severity) -> bool {
        self.messages.iter().any(|(s, _)| *s == severity)
    }

    /// The most severe message, used for coloring.
    pub fn worst(&self) -> Option<Severity> {
        self.messages.iter().map(|(s, _)| *s).min()
    }
}

/// Rules in id order with diagnostics (`rules::to_vec` in fapolicy-pyo3).
pub fn rule_items(db: &RulesDB) -> Vec<RuleItem> {
    let mut items: Vec<RuleItem> = db
        .rules()
        .into_iter()
        .map(|entry| {
            let messages = match (entry.valid, &entry.msg) {
                (true, Some(warning)) => vec![(Severity::Warning, warning.clone())],
                (true, None) => vec![],
                (false, msg) => vec![(
                    Severity::Error,
                    msg.clone().unwrap_or_else(|| "???".to_string()),
                )],
            };
            RuleItem {
                id: entry.id,
                text: entry.text.clone(),
                origin: entry.origin.clone(),
                messages,
            }
        })
        .collect();
    items.sort_by_key(|item| item.id);
    items
}

/// Rules as editor text, grouped by file (`rules::to_text` in fapolicy-pyo3).
pub fn rules_text(db: &RulesDB) -> String {
    let mut text = String::new();
    let mut last_origin: Option<&str> = None;
    for (_, (origin, entry)) in db.iter() {
        match last_origin {
            None => text.push_str(&format!("[{origin}]\n")),
            Some(last) if last == origin => text.push('\n'),
            Some(_) => text.push_str(&format!("\n\n[{origin}]\n")),
        }
        text.push_str(&entry_text(entry));
        last_origin = Some(origin);
    }
    text
}

fn entry_text(entry: &Entry) -> String {
    match entry {
        Entry::Invalid { text, .. } | Entry::InvalidSet { text, .. } => text.clone(),
        Entry::ValidRule(r) | Entry::RuleWithWarning(r, _) => r.to_string(),
        Entry::ValidSet(s) | Entry::SetWithWarning(s, _) => s.to_string(),
        e @ Entry::Comment(_) => e.to_string(),
    }
}

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ParseError(#[from] fapolicy_rules::error::Error);

/// Editor text parsed into a changeset, ready to validate or save.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub changes: RuleChanges,
    pub rules: Vec<RuleItem>,
}

impl Parsed {
    /// Parse editor text (`RuleChangeset.parse`). Fails only when the text cannot be
    /// split into rules files at all (bad `[file]` marker, no rules); individual
    /// invalid rules are reported through `rules`.
    pub fn from_text(text: &str) -> Result<Parsed, ParseError> {
        let mut changes = RuleChanges::default();
        let rules = rule_items(changes.set(text.trim())?);
        Ok(Parsed { changes, rules })
    }

    pub fn has_errors(&self) -> bool {
        self.rules.iter().any(|r| !r.is_valid())
    }
}

/// Count of messages per severity and the "rule N: message" lines for the
/// Status Information pane (`RulesStatusInfo.render_rule_status`).
pub fn status_lines(rules: &[RuleItem]) -> Vec<(Severity, Vec<String>)> {
    Severity::ALL
        .into_iter()
        .map(|severity| {
            let lines = rules
                .iter()
                .flat_map(|rule| {
                    rule.messages
                        .iter()
                        .filter(move |(s, _)| *s == severity)
                        .map(move |(_, m)| format!("rule {}: {m}", rule.id))
                })
                .collect();
            (severity, lines)
        })
        .collect()
}

#[derive(Debug, Error)]
pub enum ProfilerReloadError {
    #[error("invalid rules_file_path in the configuration")]
    NoRulesDir,
    #[error("failed to write {}: {source}", path.display())]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to signal fapolicyd: {0}")]
    Signal(#[from] fapolicy_daemon::error::Error),
}

/// Write `compiled.rules` next to the rules dir and tell fapolicyd to reload
/// (`reload_profiler_rules`), so a running profiling instance picks up the rules.
pub fn reload_profiler_rules(system: &SystemState) -> Result<(), ProfilerReloadError> {
    let path = PathBuf::from(&system.config.system.rules_file_path)
        .parent()
        .ok_or(ProfilerReloadError::NoRulesDir)?
        .join("compiled.rules");
    fapolicy_rules::write::compiled_rules(&system.rules_db, &path)
        .map_err(|source| ProfilerReloadError::Write { path, source })?;
    fapolicy_daemon::pipe::reload_rules()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[a.rules]\nallow perm=open all : all\ndeny perm=any all : all\n[b.rules]\nallow perm=execute all : all";

    #[test]
    fn text_groups_by_file() {
        let parsed = Parsed::from_text(TEXT).expect("parse");
        assert_eq!(
            rules_text(parsed.changes.get()),
            "[a.rules]\nallow perm=open all : all\ndeny perm=any all : all\n\n[b.rules]\nallow perm=execute all : all"
        );
    }

    #[test]
    fn items_carry_origin_and_validity() {
        let parsed = Parsed::from_text(TEXT).expect("parse");
        assert_eq!(parsed.rules.len(), 3);
        assert_eq!(parsed.rules[0].origin, "a.rules");
        assert_eq!(parsed.rules[2].origin, "b.rules");
        assert!(!parsed.has_errors());
        assert_eq!(
            parsed.rules.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn invalid_rule_is_an_error_not_a_parse_failure() {
        let parsed =
            Parsed::from_text("[a.rules]\nallow perm=open all : all\nallow bogus").expect("parse");
        assert!(parsed.has_errors());
        let bad = &parsed.rules[1];
        assert!(!bad.is_valid());
        assert_eq!(bad.worst(), Some(Severity::Error));
        let status = status_lines(&parsed.rules);
        assert_eq!(status[0].0, Severity::Error);
        assert_eq!(status[0].1.len(), 1);
        assert!(status[0].1[0].starts_with("rule 2: "), "{:?}", status[0].1);
    }

    #[test]
    fn empty_text_is_a_parse_failure() {
        assert!(Parsed::from_text("").is_err());
        assert!(Parsed::from_text("[a.rules]\n").is_err());
    }
}
