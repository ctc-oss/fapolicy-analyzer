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

use std::collections::HashMap;
use std::path::PathBuf;

use fapolicy_rules::db::{Entry, DB as RulesDB};
use fapolicy_rules::error::Error as RuleError;
use fapolicy_rules::ops::Changeset as RuleChanges;
use fapolicy_rules::Target;
use thiserror::Error;

use crate::store::SystemState;
use crate::textdoc::Diagnostic;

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

/// File markers and original fragment bodies in backend policy order.
pub fn rules_text(db: &RulesDB) -> String {
    db.editor_text()
}

#[derive(Debug, Error)]
pub enum ParseError {
    #[error(transparent)]
    Rules(#[from] RuleError),
    #[error("rules parser panicked")]
    Panicked,
}

impl ParseError {
    pub fn diagnostic(&self) -> Diagnostic {
        let line = match self {
            Self::Rules(RuleError::MalformedFileMarker(line, _)) => line.checked_sub(1),
            _ => None,
        };
        Diagnostic {
            line,
            severity: Severity::Error,
            message: self.to_string(),
        }
    }
}

/// A structurally readable policy can still contain invalid rules or sets.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub changes: RuleChanges,
    pub validation_error: Option<String>,
}

impl Parsed {
    pub fn from_text(text: &str, target: Target) -> Result<Parsed, ParseError> {
        std::panic::catch_unwind(|| {
            let mut changes = RuleChanges::default();
            changes.set_target(target);
            let validation_error = changes.set(text)?.validation_error();
            Ok(Parsed {
                changes,
                validation_error,
            })
        })
        .unwrap_or(Err(ParseError::Panicked))
    }
}

/// For loaded documents, trust the backend's file boundaries. An invalid
/// policy line on disk can itself look like a marker, even a duplicate one.
pub fn loaded_diagnostics(db: &RulesDB) -> Vec<Diagnostic> {
    let mut start = 1; // first marker
    let mut starts = HashMap::new();
    for (name, body) in db.source_files() {
        starts.insert(name.as_str(), start);
        // editor_text inserts one separator LF and the next marker.
        start += body.matches('\n').count() + 2;
    }
    diagnostics_at(db, starts)
}

/// The database is version-sorted even when the user typed the fragments
/// out of order. Relate each source location to the actual buffer via its
/// marker. An unmarked initial fragment starts on editor line zero.
pub fn diagnostics(db: &RulesDB, text: &str) -> Vec<Diagnostic> {
    let starts: HashMap<_, _> = text
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let name = line.trim().strip_prefix('[')?.strip_suffix(']')?;
            Some((name, index + 1))
        })
        .collect();
    diagnostics_at(db, starts)
}

fn diagnostics_at(db: &RulesDB, starts: HashMap<&str, usize>) -> Vec<Diagnostic> {
    let mut rule_id = 0;
    db.iter()
        .filter_map(|(&fk, (origin, entry))| {
            let (severity, message, is_rule) = match entry {
                Entry::Invalid { error, .. } => (Severity::Error, error, true),
                Entry::InvalidSet { error, .. } => (Severity::Error, error, false),
                Entry::RuleWithWarning(_, warning) => (Severity::Warning, warning, true),
                Entry::SetWithWarning(_, warning) => (Severity::Warning, warning, false),
                Entry::ValidRule(_) => {
                    rule_id += 1;
                    return None;
                }
                _ => return None,
            };
            let source_line = db.line(fk);
            let start = starts.get(origin.as_str()).copied().unwrap_or(0);
            let message = format!("{origin}:{source_line}: {message}");
            let message = if is_rule {
                rule_id += 1;
                format!("rule {rule_id}: {message}")
            } else {
                message
            };
            Some(Diagnostic {
                severity,
                message,
                line: Some(start + source_line - 1),
            })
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

    use fapolicy_rules::DEFAULT_TARGET;

    #[test]
    fn source_bodies_survive_validation_and_save_in_policy_order() {
        let a = "\r\n# café\r\n  allow perm=open all : all  \r\n\r\n";
        let b = "\t\ndeny perm=any all : all\t  ";
        let text = format!("[10-end.rules]\n{b}\n[2-start.rules]\n{a}");
        let parsed = Parsed::from_text(&text, DEFAULT_TARGET).expect("parse");
        assert!(parsed.validation_error.is_none());
        assert_eq!(parsed.changes.src(), Some(&text));
        let db = parsed.changes.get();
        assert_eq!(
            rules_text(db),
            format!("[2-start.rules]\n{a}\n[10-end.rules]\n{b}")
        );
        let rules = rule_items(db);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].origin, "2-start.rules");
        assert_eq!(rules[0].text, "  allow perm=open all : all  ");
        assert_eq!(rules[1].origin, "10-end.rules");
        assert_eq!(rules[1].text, "deny perm=any all : all\t  ");
        assert_eq!(rules.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn bracketed_body_is_not_a_marker_when_loading_from_disk() {
        let dir = tempfile::tempdir().expect("rules directory");
        let path = dir.path().join("rules.d");
        std::fs::create_dir(&path).expect("rules.d");
        std::fs::write(path.join("a.rules"), "[a.rules]\r\nallow bogus\r\n").expect("first file");
        std::fs::write(path.join("b.rules"), "\ndeny bogus").expect("second file");
        let db = fapolicy_rules::read::load_rules_db(path.to_str().expect("path")).expect("load");
        assert_eq!(
            rules_text(&db),
            "[a.rules]\n[a.rules]\r\nallow bogus\r\n\n[b.rules]\n\ndeny bogus"
        );
        let lines: Vec<_> = loaded_diagnostics(&db)
            .into_iter()
            .map(|d| d.line)
            .collect();
        assert_eq!(lines, [Some(1), Some(2), Some(6)]);
    }

    #[test]
    fn malformed_set_needs_override_when_every_rule_is_valid() {
        let text = "[a.rules]\n\r\n%users=alice,\r\nallow perm=any all : all\r\n";
        let parsed = Parsed::from_text(text, DEFAULT_TARGET).expect("parse");
        let db = parsed.changes.get();
        assert!(rule_items(db).iter().all(RuleItem::is_valid));
        let problem = parsed.validation_error.expect("set error");
        assert!(problem.starts_with("a.rules:2:"));
        assert_eq!(
            diagnostics(db, text),
            vec![Diagnostic {
                severity: Severity::Error,
                line: Some(2),
                message: problem
            }]
        );
    }

    #[test]
    fn target_specific_set_diagnostic_clears_on_newer_target() {
        let text = "[base.rules]\n%languages=text/plain\n%languages+=text/x-ruby\nallow perm=any all : ftype=%languages";
        let old = Parsed::from_text(text, (1, 6, 0)).expect("parse");
        let new = Parsed::from_text(text, DEFAULT_TARGET).expect("parse");
        assert!(old
            .validation_error
            .expect("unsupported append")
            .starts_with("base.rules:2:"));
        assert_eq!(diagnostics(old.changes.get(), text)[0].line, Some(2));
        assert!(new.validation_error.is_none());
        assert!(diagnostics(new.changes.get(), text).is_empty());
    }

    #[test]
    fn target_warnings_are_located_but_need_no_override() {
        let text = "[test.rules]\n\nallow perm=any all : path=ld_so";
        let parsed = Parsed::from_text(text, (2, 0, 1)).expect("parse");
        assert!(parsed.validation_error.is_none());
        let db = parsed.changes.get();
        let messages = diagnostics(db, text);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].severity, Severity::Warning);
        assert_eq!(messages[0].line, Some(2));
        assert!(messages[0].message.contains("ld_so"));
        assert_eq!(rule_items(db)[0].worst(), Some(Severity::Warning));
    }

    #[test]
    fn diagnostic_lines_follow_the_buffer_even_for_reordered_identical_rules() {
        let text = "[b.rules]\r\n# comment\r\nallow bogus\r\n\n[a.rules]\n\nallow perm=open all : all\nallow bogus";
        let parsed = Parsed::from_text(text, DEFAULT_TARGET).expect("parse");
        let db = parsed.changes.get();
        assert_eq!(rule_items(db)[1].worst(), Some(Severity::Error));
        let messages = diagnostics(db, text);
        assert_eq!(messages.len(), 2);
        assert!(messages[0].message.starts_with("rule 2: a.rules:3: "));
        assert_eq!(messages[0].line, Some(7));
        assert!(messages[1].message.starts_with("rule 3: b.rules:2: "));
        assert_eq!(messages[1].line, Some(2));
    }

    #[test]
    fn unmarked_fragment_uses_the_first_line_as_its_origin() {
        let text = "\nallow bogus\n";
        let parsed = Parsed::from_text(text, DEFAULT_TARGET).expect("parse");
        assert_eq!(diagnostics(parsed.changes.get(), text)[0].line, Some(1));
    }

    #[test]
    fn structural_errors_cannot_be_saved_as_drafts() {
        for text in ["", "[a.rules]\n", "[a.rules]\n%users=alice,\n"] {
            assert!(Parsed::from_text(text, DEFAULT_TARGET).is_err());
        }
        let error = Parsed::from_text("\n\n[broken", DEFAULT_TARGET).unwrap_err();
        assert_eq!(error.diagnostic().line, Some(2));
    }
}
