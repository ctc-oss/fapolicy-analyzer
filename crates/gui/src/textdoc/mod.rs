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

//! The line-oriented documents edited as text on the Config and Trust Filter
//! pages (`fapolicyd.conf` and `fapolicyd-filter.conf`), replacing the
//! fapolicy-pyo3 pieces those pages used: `config_text` / `trust_filter_text`,
//! `config_info` / `trust_filter_info` and `ConfigChangeset` /
//! `TrustFilterChangeset` (`parse`, `is_valid`). GTK-free.

pub mod highlight;

use std::panic::{catch_unwind, AssertUnwindSafe};

use fapolicy_daemon::conf::ops::Changeset as ConfigChanges;
use fapolicy_daemon::conf::{self, ValidationTarget};
use fapolicy_trust::filter;
use fapolicy_trust::filter::ops::Changeset as FilterChanges;
use thiserror::Error;

use crate::i18n::tr;
use crate::rules::Severity;
use crate::store::{Changeset, SystemState};

/// Which document a page edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextDoc {
    /// fapolicyd.conf (Daemon > Config)
    Config,
    /// fapolicyd-filter.conf (Daemon > Trust Filter)
    Filter,
}

/// A refresh may replace a clean editor. While a save is in flight even
/// reverting to the old baseline is a newer edit, so compare to the submission.
pub(crate) fn preserve_buffer(
    current: &str,
    loaded: Option<&str>,
    submitted: Option<&str>,
) -> bool {
    submitted
        .or(loaded)
        .is_some_and(|previous| previous != current)
}

/// One status message, with the editor line it belongs to when known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// 0-based line in the editor text.
    pub line: Option<usize>,
}

fn config_diagnostics(db: &conf::DB, target: ValidationTarget<'_>) -> Vec<Diagnostic> {
    db.diagnostics(target)
        .into_iter()
        .map(|item| {
            let severity = match item.severity {
                conf::Severity::Error => Severity::Error,
                conf::Severity::Warning | conf::Severity::DraftOnly => Severity::Warning,
                conf::Severity::Info => Severity::Info,
            };
            // DraftOnly never requires the save override. Make the separate
            // publication restriction explicit among the ordinary warnings.
            let message = if item.severity == conf::Severity::DraftOnly {
                format!("{} {item}", tr("Draft only. Resolve before deployment."))
            } else {
                item.to_string()
            };
            Diagnostic {
                severity,
                message,
                line: item.line.checked_sub(1),
            }
        })
        .collect()
}

// The filter API embeds the one-based line in its message. Keep messages
// without a location (e.g. an empty filter) in the status pane only.
fn filter_line(message: &str) -> Option<usize> {
    let (number, _) = message.strip_prefix("Line ")?.split_once(": ")?;
    number.parse::<usize>().ok()?.checked_sub(1)
}

fn filter_diagnostics(db: &filter::DB) -> Vec<Diagnostic> {
    db.diagnostics()
        .iter()
        .map(|item| Diagnostic {
            severity: if item.warning {
                Severity::Warning
            } else {
                Severity::Error
            },
            message: item.message.clone(),
            line: filter_line(&item.message),
        })
        .collect()
}

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("{0}")]
    Config(#[from] fapolicy_daemon::conf::error::Error),
    #[error("{0}")]
    Filter(#[from] fapolicy_trust::filter::error::Error),
    #[error("the parser failed on this text")]
    Panicked,
}

/// Editor text parsed into a changeset, ready to validate or save.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub changeset: Changeset,
    pub diagnostics: Vec<Diagnostic>,
    /// Only errors require an override to save a draft.
    pub valid: bool,
}

impl TextDoc {
    /// The document text of a system (`config_text()` / `trust_filter_text()`).
    pub fn text(self, system: &SystemState) -> String {
        match self {
            TextDoc::Config => system.daemon_config.text().to_owned(),
            TextDoc::Filter => system.trust_filter_config.text().to_owned(),
        }
    }

    /// Messages for a system's document, located in [`TextDoc::text`]
    /// (`config_info()` / `trust_filter_info()`).
    pub fn diagnostics(self, system: &SystemState) -> Vec<Diagnostic> {
        match self {
            TextDoc::Config => config_diagnostics(&system.daemon_config, system.config_target()),
            TextDoc::Filter => filter_diagnostics(&system.trust_filter_config),
        }
    }

    /// Validate and stage the exact editor contents against the selected system.
    pub fn parse(self, text: &str, target: ValidationTarget<'_>) -> Result<Parsed, ParseError> {
        // The parsers are not hardened against every input. Keep a parser
        // panic from taking the UI down.
        catch_unwind(AssertUnwindSafe(|| self.parse_unguarded(text, target)))
            .unwrap_or(Err(ParseError::Panicked))
    }

    fn parse_unguarded(
        self,
        text: &str,
        target: ValidationTarget<'_>,
    ) -> Result<Parsed, ParseError> {
        let (changeset, diagnostics) = match self {
            TextDoc::Config => {
                let mut changes = ConfigChanges::default();
                let diagnostics = config_diagnostics(changes.set(text)?, target);
                (Changeset::DaemonConfig(changes), diagnostics)
            }
            TextDoc::Filter => {
                let mut changes = FilterChanges::default();
                let diagnostics = filter_diagnostics(changes.set(text)?);
                (Changeset::TrustFilter(changes), diagnostics)
            }
        };
        Ok(Parsed {
            valid: !diagnostics.iter().any(|d| d.severity == Severity::Error),
            diagnostics,
            changeset,
        })
    }

    /// Toolbar group name (the Python action dict key).
    pub fn action_group(self) -> &'static str {
        match self {
            TextDoc::Config => "config",
            TextDoc::Filter => "trust filter",
        }
    }

    pub fn validate_tooltip(self) -> String {
        tr(match self {
            TextDoc::Config => "Validate Config",
            TextDoc::Filter => "Validate Filter",
        })
    }

    pub fn save_tooltip(self) -> String {
        tr(match self {
            TextDoc::Config => "Save Config",
            TextDoc::Filter => "Save Filter",
        })
    }

    /// `CONFIG_CHANGESET_PARSE_ERROR` / `TRUST_FILTER_CHANGESET_PARSE_ERROR`
    pub fn parse_error_message(self) -> String {
        tr(match self {
            TextDoc::Config => "Error parsing the config text. See log for more details.",
            TextDoc::Filter => "Error parsing the package filter text. See log for more details.",
        })
    }

    /// Status header for errors (`_STATUS_HEADERS["e"]`; the filter msgid's
    /// spelling is the Python one, so the catalog entry matches).
    pub fn invalid_header(self) -> String {
        tr(match self {
            TextDoc::Config => "configuration syntax error(s)",
            TextDoc::Filter => "invalid filters(s) found",
        })
    }
}

/// Messages per severity for the Status Information pane
/// (`render_config_status` / `render_filter_status`).
pub fn status_lines(diagnostics: &[Diagnostic]) -> Vec<(Severity, Vec<String>)> {
    Severity::ALL
        .into_iter()
        .map(|severity| {
            let lines = diagnostics
                .iter()
                .filter(|d| d.severity == severity)
                .map(|d| d.message.clone())
                .collect();
            (severity, lines)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_daemon::{conf::WorkerLimits, fapolicyd::Version};

    fn parse(doc: TextDoc, text: &str) -> Parsed {
        doc.parse(text, ValidationTarget::default()).expect("parse")
    }

    #[test]
    fn imports_and_save_completions_preserve_later_edits() {
        let loaded = Some("old");
        let submitted = Some("saved");
        assert!(!preserve_buffer("", None, None));
        assert!(!preserve_buffer("old", loaded, None));
        assert!(preserve_buffer("edited", loaded, None));
        assert!(!preserve_buffer("saved", loaded, submitted));
        assert!(preserve_buffer("edited", loaded, submitted));
        assert!(preserve_buffer("old", loaded, submitted));
    }

    #[test]
    fn exact_text_and_diagnostics_survive_draft_reload() {
        let mut system = SystemState::empty(&Default::default());
        system.daemon_version = Version::Unknown;
        for (doc, text) in [
            (
                TextDoc::Config,
                "\n  # café  \r\n \npermissive=0\n\nbogus = 1\n  ",
            ),
            (
                TextDoc::Filter,
                "  + /usr/\r\n\n   \n# café\n\t- invalid  \n\n",
            ),
        ] {
            let parsed = parse(doc, text);
            assert!(!parsed.valid);
            let source = match &parsed.changeset {
                Changeset::DaemonConfig(cs) => cs.src(),
                Changeset::TrustFilter(cs) => cs.src(),
                _ => unreachable!(),
            };
            assert_eq!(source.map(String::as_str), Some(text));
            let draft = parsed.changeset.apply_to(&system).expect("stage");
            assert_eq!(doc.text(&draft), text);
            assert_eq!(doc.diagnostics(&draft), parsed.diagnostics);
        }
    }

    #[test]
    fn config_errors_keep_their_source_lines() {
        let text = "\n\n# fapolicyd\npermissive = 0\n\n\n\nbogus = 1\nq_size = 640\nnot a pair\n";
        let parsed = parse(TextDoc::Config, text);
        assert!(!parsed.valid);
        assert_eq!(parsed.diagnostics[0].line, Some(7));
        assert_eq!(parsed.diagnostics[1].line, Some(9));
        assert_eq!(
            status_lines(&parsed.diagnostics)[0].1,
            ["Line 8: Invalid: bogus=1", "Line 10: Malformed: not a pair"]
        );
    }

    #[test]
    fn draft_only_warns_without_requiring_a_save_override() {
        let target = ValidationTarget::default();
        // Missing final newline is a compatibility issue on an unknown target.
        let parsed = parse(TextDoc::Config, "q_size = 640");
        assert!(parsed.valid);
        let Changeset::DaemonConfig(cs) = parsed.changeset else {
            unreachable!()
        };
        assert!(cs.get().first_error(target).is_none());
        assert!(cs.get().publication_error(target).is_some());
        assert_eq!(parsed.diagnostics.len(), 1);
        let warning = &parsed.diagnostics[0];
        assert_eq!(warning.severity, Severity::Warning);
        assert_eq!(warning.line, Some(0));
        assert!(warning.message.contains("Draft only"));
        assert!(parse(TextDoc::Config, "q_size = 640\n")
            .diagnostics
            .is_empty());
    }

    #[test]
    fn target_capabilities_distinguish_advice_from_deployment_blockers() {
        let text = "integrity = ima\n";
        for (ima, expected) in [
            (None, Some(Severity::Info)),
            (Some(false), Some(Severity::Warning)),
            (Some(true), None),
        ] {
            let target = ValidationTarget {
                ima,
                ..Default::default()
            };
            let parsed = TextDoc::Config.parse(text, target).expect("parse");
            assert!(parsed.valid);
            assert_eq!(parsed.diagnostics.first().map(|d| d.severity), expected);
            let Changeset::DaemonConfig(cs) = parsed.changeset else {
                unreachable!()
            };
            assert_eq!(
                cs.get().publication_error(target).is_some(),
                ima == Some(false)
            );
        }
    }

    #[test]
    fn config_validation_uses_the_target_version_and_worker_limits() {
        let text = "\n# workers\ndecision_threads = 4\n";
        let mut system = SystemState::empty(&Default::default());
        system.daemon_version = Version::Release {
            major: 1,
            minor: 5,
            patch: 0,
        };
        let old = TextDoc::Config
            .parse(text, system.config_target())
            .expect("parse");
        assert!(!old.valid);
        assert!(old.diagnostics[0]
            .message
            .contains("requires fapolicyd 2.0.0"));
        let mut draft = old.changeset.apply_to(&system).expect("stage");
        assert_eq!(TextDoc::Config.diagnostics(&draft), old.diagnostics);

        draft.daemon_version = Version::Release {
            major: 2,
            minor: 0,
            patch: 0,
        };
        let offline = TextDoc::Config
            .parse(text, draft.config_target())
            .expect("parse");
        assert!(offline.valid);
        assert_eq!(TextDoc::Config.diagnostics(&draft), offline.diagnostics);
        assert!(offline
            .diagnostics
            .iter()
            .all(|d| d.severity == Severity::Info));
        assert!(offline
            .diagnostics
            .iter()
            .any(|d| d.message.contains("Offline target")));

        let limited = ValidationTarget {
            workers: Some(WorkerLimits {
                online_cpus: Some(2),
                max_open_files: Some(65536),
                memory_budget: None,
            }),
            ..draft.config_target()
        };
        let parsed = TextDoc::Config.parse(text, limited).expect("parse");
        assert!(!parsed.valid);
        assert!(parsed.diagnostics.iter().any(|d| d.line == Some(2)
            && d.severity == Severity::Error
            && d.message.contains("online CPU count of 2")));
    }

    #[test]
    fn filter_errors_use_parser_diagnostics_without_incomplete_tree_warnings() {
        let parsed = parse(
            TextDoc::Filter,
            "\n# filter\n+ /usr\n - share\n    + doc\n\n+ relative\n",
        );
        assert!(!parsed.valid);
        assert_eq!(parsed.diagnostics.len(), 1);
        assert_eq!(parsed.diagnostics[0].line, Some(4));
        assert_eq!(
            status_lines(&parsed.diagnostics)[0].1,
            ["Line 5: Malformed: Indentation skips a parent level"]
        );
    }

    #[test]
    fn filter_warnings_follow_the_source_even_across_blank_lines() {
        let parsed = parse(
            TextDoc::Filter,
            "\n+ /usr\n  \n# comment\n - share\n+ relative\n",
        );
        assert!(parsed.valid);
        assert_eq!(parsed.diagnostics[0].line, Some(1));
        assert_eq!(parsed.diagnostics[1].line, Some(5));
        assert_eq!(
            status_lines(&parsed.diagnostics)[1].1,
            [
                "Line 2: A parent rule without a trailing '/' has no directory fallback",
                "Line 6: Top-level filter path is relative",
            ]
        );
    }

    #[test]
    fn filter_without_rules_has_a_document_error() {
        for text in ["", "  \n# no rules\n"] {
            let parsed = parse(TextDoc::Filter, text);
            assert!(!parsed.valid);
            assert_eq!(parsed.diagnostics.len(), 1);
            assert_eq!(parsed.diagnostics[0].line, None);
            assert_eq!(parsed.diagnostics[0].severity, Severity::Error);
        }
    }
}
