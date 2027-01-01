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

use std::fmt::Display;
use std::panic::{catch_unwind, AssertUnwindSafe};

use fapolicy_daemon::conf::ops::Changeset as ConfigChanges;
use fapolicy_daemon::conf::Line as ConfLine;
use fapolicy_trust::filter::ops::Changeset as FilterChanges;
use fapolicy_trust::filter::Line as FilterLine;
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

/// One status message, with the editor line it belongs to when known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// 0-based line in the editor text.
    pub line: Option<usize>,
}

/// One document line's state as reported by the parser.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LineInfo {
    blank: bool,
    message: Option<(Severity, String)>,
}

fn conf_line(line: &ConfLine) -> LineInfo {
    let message = match line {
        ConfLine::Invalid { k, v } => Some(format!("Invalid: {k}={v}")),
        ConfLine::Malformed(s) => Some(format!("Malformed: {s}")),
        ConfLine::Duplicate(s) => Some(format!("Duplicated: {s}")),
        ConfLine::Valid(_) | ConfLine::Comment(_) | ConfLine::BlankLine => None,
    };
    LineInfo {
        blank: matches!(line, ConfLine::BlankLine),
        message: message.map(|m| (Severity::Error, m)),
    }
}

fn filter_line(line: &FilterLine) -> LineInfo {
    let message = match line {
        FilterLine::Invalid(s) => Some((Severity::Error, format!("Invalid: {s}"))),
        FilterLine::Malformed(s) => Some((Severity::Error, format!("Malformed: {s}"))),
        FilterLine::Duplicate(s) => Some((Severity::Error, format!("Duplicated: {s}"))),
        FilterLine::ValidWithWarning(_, m) => Some((Severity::Warning, m.clone())),
        FilterLine::Valid(_) | FilterLine::Comment(_) | FilterLine::BlankLine => None,
    };
    LineInfo {
        blank: matches!(line, FilterLine::BlankLine),
        message,
    }
}

/// Lines joined for the editor (`conf_to_text` / `filter_to_text`).
fn lines_text<T: Display>(lines: impl Iterator<Item = T>) -> String {
    lines
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_start()
        .to_owned()
}

/// Editor lines (0-based) that the parser turned into non-blank document lines,
/// in order. The text is trimmed before parsing; the config parser drops blank
/// and whitespace-only lines while the filter parser keeps every line, so only
/// truly empty lines are skipped for the filter.
fn content_lines(doc: TextDoc, text: &str) -> Vec<usize> {
    let trimmed = text.trim();
    let leading = text.trim_start();
    let first_line = text[..text.len() - leading.len()].matches('\n').count();
    trimmed
        .split('\n')
        .enumerate()
        .filter(|(_, line)| match doc {
            TextDoc::Config => !line.trim().is_empty(),
            TextDoc::Filter => !line.is_empty(),
        })
        .map(|(i, _)| first_line + i)
        .collect()
}

/// Messages of a parsed document, located in `text` (the text it was parsed from).
fn diagnostics(doc: TextDoc, text: &str, lines: Vec<LineInfo>) -> Vec<Diagnostic> {
    let mut editor_lines = content_lines(doc, text).into_iter();
    lines
        .into_iter()
        .filter(|info| !info.blank)
        .filter_map(|info| {
            let line = editor_lines.next();
            info.message.map(|(severity, message)| Diagnostic {
                severity,
                message,
                line,
            })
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
    pub valid: bool,
}

impl TextDoc {
    /// The document text of a system (`config_text()` / `trust_filter_text()`).
    pub fn text(self, system: &SystemState) -> String {
        match self {
            TextDoc::Config => lines_text(system.daemon_config.iter()),
            TextDoc::Filter => lines_text(system.trust_filter_config.iter()),
        }
    }

    /// Messages for a system's document, located in [`TextDoc::text`]
    /// (`config_info()` / `trust_filter_info()`).
    pub fn diagnostics(self, system: &SystemState) -> Vec<Diagnostic> {
        let text = self.text(system);
        let lines = match self {
            TextDoc::Config => system.daemon_config.iter().map(conf_line).collect(),
            TextDoc::Filter => system.trust_filter_config.iter().map(filter_line).collect(),
        };
        diagnostics(self, &text, lines)
    }

    /// Parse editor text (`ConfigChangeset.parse` / `TrustFilterChangeset.parse`).
    /// Invalid lines are reported through `diagnostics`; an error means the text
    /// could not be read at all.
    pub fn parse(self, text: &str) -> Result<Parsed, ParseError> {
        // The parsers are not hardened against every input; a panic in one must
        // not take the UI down with it.
        catch_unwind(AssertUnwindSafe(|| self.parse_unguarded(text)))
            .unwrap_or(Err(ParseError::Panicked))
    }

    fn parse_unguarded(self, text: &str) -> Result<Parsed, ParseError> {
        match self {
            TextDoc::Config => {
                let mut changes = ConfigChanges::default();
                let db = changes.set(text.trim())?;
                let valid = db.is_valid();
                let lines = db.iter().map(conf_line).collect();
                Ok(Parsed {
                    diagnostics: diagnostics(self, text, lines),
                    valid,
                    changeset: Changeset::DaemonConfig(changes),
                })
            }
            TextDoc::Filter => {
                let mut changes = FilterChanges::default();
                let db = changes.set(text.trim())?;
                let valid = db.is_valid();
                let lines = db.iter().map(filter_line).collect();
                Ok(Parsed {
                    diagnostics: diagnostics(self, text, lines),
                    valid,
                    changeset: Changeset::TrustFilter(changes),
                })
            }
        }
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
            TextDoc::Config => "invalid config(s) found",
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

    fn located(diagnostics: &[Diagnostic]) -> Vec<(Severity, Option<usize>)> {
        diagnostics.iter().map(|d| (d.severity, d.line)).collect()
    }

    #[test]
    fn config_messages_and_lines() {
        let text = "\n\n# fapolicyd\npermissive = 0\n\n\n\nbogus = 1\nq_size = 640\nnot a pair\nuid = fapolicyd\n";
        let parsed = TextDoc::Config.parse(text).expect("parse");
        assert!(!parsed.valid);
        assert!(matches!(parsed.changeset, Changeset::DaemonConfig(_)));
        let messages: Vec<_> = parsed
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect();
        assert_eq!(messages, vec!["Invalid: bogus=1", "Malformed: not a pair"]);
        assert_eq!(
            located(&parsed.diagnostics),
            vec![(Severity::Error, Some(7)), (Severity::Error, Some(9))]
        );
    }

    #[test]
    fn valid_config() {
        let parsed = TextDoc::Config
            .parse("permissive = 0\nq_size = 640")
            .expect("parse");
        assert!(parsed.valid);
        assert!(parsed.diagnostics.is_empty());
    }

    #[test]
    fn filter_messages_and_lines() {
        let text = "\n# filter\n+ /usr\n - share\n    + doc\n\n+ relative\n";
        let parsed = TextDoc::Filter.parse(text).expect("parse");
        assert!(!parsed.valid);
        assert!(matches!(parsed.changeset, Changeset::TrustFilter(_)));
        assert_eq!(
            located(&parsed.diagnostics),
            vec![
                (Severity::Warning, Some(2)),
                (Severity::Error, Some(4)),
                (Severity::Warning, Some(6)),
            ]
        );
        // A skipped nesting level is invalid. Directory fallback and
        // relative-root diagnostics are advisory in the current parser.
        let status = status_lines(&parsed.diagnostics);
        assert_eq!(status[0].1, ["Invalid:     + doc"]);
        assert_eq!(
            status[1].1,
            [
                "A parent rule without a trailing '/' has no directory fallback",
                "Top-level filter path is relative",
            ]
        );
        assert!(status[2].1.is_empty());
    }

    #[test]
    fn whitespace_only_filter_line_counts() {
        // the filter parser keeps a whitespace-only line as an entry
        let text = "+ /usr\n  \n+ /opt\n - x\n   bad";
        let parsed = TextDoc::Filter.parse(text).expect("parse");
        let db_lines = match &parsed.changeset {
            Changeset::TrustFilter(cs) => cs.get().iter().count(),
            _ => unreachable!(),
        };
        assert_eq!(db_lines, 5);
        assert_eq!(content_lines(TextDoc::Filter, text), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn text_round_trips_through_parse() {
        let text = "# c\npermissive = 0\n\nq_size = 640";
        let parsed = TextDoc::Config.parse(text).expect("parse");
        let Changeset::DaemonConfig(cs) = parsed.changeset else {
            unreachable!()
        };
        assert_eq!(lines_text(cs.get().iter()), text);
    }
}
