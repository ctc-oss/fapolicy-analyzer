/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::config::{ConfigToken, DatabaseSize, IntegritySource, TrustBackend};
use super::parse::{syslog_fields, MAX_SYSLOG_FIELDS};
use super::{Line, DB};
use crate::fapolicyd::Version;
use std::collections::HashSet;
use std::fmt;

/// Build options are independent of the release. Leave them unknown unless
/// the selected target supplies evidence of support.
#[derive(Clone, Copy)]
pub struct ValidationTarget<'a> {
    pub version: &'a Version,
    pub rpm: Option<bool>,
    /// Availability of the Debian backend on the selected target.
    pub deb: Option<bool>,
    /// Whether the target can read the IMA attributes required at startup.
    pub ima: Option<bool>,
    pub filesystem_mark: Option<bool>,
    /// Only a live target supplies host limits. Offline files have none.
    pub workers: Option<super::WorkerLimits>,
}

impl Default for ValidationTarget<'_> {
    fn default() -> Self {
        Self {
            version: &Version::Unknown,
            rpm: None,
            deb: None,
            ima: None,
            filesystem_mark: None,
            workers: None,
        }
    }
}

impl ValidationTarget<'_> {
    /// An unknown target can inspect a new setting, but its support must be
    /// established before deployment.
    fn requires(
        &self,
        setting: &str,
        minimum: (u8, u8, u8),
        emit: &mut impl FnMut(Severity, String),
    ) {
        let severity = match *self.version {
            Version::Unknown => Severity::DraftOnly,
            Version::Release {
                major,
                minor,
                patch,
            } if (major, minor, patch) >= minimum => return,
            Version::Release { .. } => Severity::Error,
        };
        let (major, minor, patch) = minimum;
        emit(
            severity,
            format!("{setting} requires fapolicyd {major}.{minor}.{patch} or later"),
        );
    }

    fn syslog_format(
        &self,
        value: &str,
        emit: &mut impl FnMut(Severity, String),
    ) -> Result<(), String> {
        for (index, field) in syslog_fields(value)?.enumerate() {
            if index == MAX_SYSLOG_FIELDS {
                emit(
                    Severity::Warning,
                    format!("The daemon ignores syslog_format fields after the first {MAX_SYSLOG_FIELDS}"),
                );
                break;
            }
            match field {
                "filehash" => self.requires("syslog_format field 'filehash'", (1, 4, 2), emit),
                "mode" => {
                    let severity = match self.version {
                        Version::Unknown => Severity::DraftOnly,
                        Version::Release {
                            major: 1,
                            minor: 0..=4,
                            ..
                        } => continue,
                        Version::Release { .. } => Severity::Error,
                    };
                    emit(
                        severity,
                        "The syslog_format field 'mode' was removed in fapolicyd 1.5".into(),
                    );
                }
                _ => (),
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    /// Editable syntax which must be corrected before publication.
    DraftOnly,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub line: usize,
    pub severity: Severity,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Line {}: {}", self.line, self.message)
    }
}

impl DB {
    pub fn first_error(&self, target: ValidationTarget<'_>) -> Option<Diagnostic> {
        self.diagnostics(target)
            .into_iter()
            .find(|item| item.severity == Severity::Error)
    }

    pub fn publication_error(&self, target: ValidationTarget<'_>) -> Option<Diagnostic> {
        self.diagnostics(target)
            .into_iter()
            .find(|item| matches!(item.severity, Severity::Error | Severity::DraftOnly))
    }

    pub fn diagnostics(&self, target: ValidationTarget<'_>) -> Vec<Diagnostic> {
        use Severity::*;
        // get_line uses fgets with space reserved for both newline and NUL.
        let legacy = matches!(
            target.version,
            Version::Release {
                major: 1,
                minor: 0..=4,
                ..
            }
        );
        let max = if legacy { 158 } else { 8190 };
        let mut filesystem_marks = false;
        let mut ignored_mount_line = None;
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        let mut raw_lines = self.text().split_inclusive('\n');
        for (index, line) in self.iter().enumerate() {
            let mut emit = |severity, message: String| {
                result.push(Diagnostic {
                    line: index + 1,
                    severity,
                    message,
                });
            };
            let raw = raw_lines.next().unwrap_or_default();
            let text = raw.strip_suffix('\n').unwrap_or(raw);
            if text.contains('\0') {
                emit(
                    Error,
                    "Embedded NUL truncates the configuration line".into(),
                );
            } else if text.len() > max {
                emit(Error, format!("Daemon skips lines longer than {max} bytes"));
            } else if text.len() > 158 && matches!(target.version, Version::Unknown) {
                emit(
                    DraftOnly,
                    "Lines longer than 158 bytes require fapolicyd 1.5 or later".into(),
                );
            } else if !raw.ends_with('\n')
                && matches!(
                    target.version,
                    Version::Release {
                        major: 1,
                        minor: 0..=3,
                        ..
                    }
                )
            {
                emit(
                    Error,
                    "Daemon skips the final line without a newline".into(),
                );
            }
            if matches!(line, Line::BlankLine | Line::Comment(_)) {
                if text
                    .trim_start_matches(' ')
                    .starts_with(char::is_whitespace)
                {
                    emit(
                        Error,
                        "Only spaces may precede a comment or blank line".into(),
                    );
                }
                continue;
            }
            let (key, value) = text
                .split_once('=')
                .map(|(k, v)| (k.trim(), v.trim()))
                .unwrap_or_default();
            if !key.is_empty() && !seen.insert(key) {
                emit(Error, format!("Duplicated: {key}"));
            }
            let supported = match key {
                "rpm_sha256_only" => target.rpm,
                "allow_filesystem_mark" => target.filesystem_mark,
                _ => Some(true),
            };
            if matches!(line, Line::Valid(_)) || supported == Some(false) {
                if !raw.ends_with('\n') && matches!(target.version, Version::Unknown) {
                    emit(
                        DraftOnly,
                        "Add a final newline for compatibility with fapolicyd before 1.4".into(),
                    );
                }
                // nv_split uses literal spaces, not arbitrary whitespace.
                let words = text.split(' ').filter(|s| !s.is_empty());
                if key == "ignore_mounts" && value.contains(' ') {
                    emit(
                        DraftOnly,
                        "Remove spaces in ignore_mounts before deployment. The daemon reads only the first word.".into(),
                    );
                } else if !words.eq([key, "=", value]) {
                    emit(
                        DraftOnly,
                        "Use spaces around '=' and a single value before deployment".into(),
                    );
                }
                // On unsupported builds the daemon skips even numeric parsing.
                if supported == Some(false) {
                    emit(Warning, format!("{key} is ignored by this build"));
                    continue;
                }
            }
            if key == "syslog_format" {
                if let Err(message) = target.syslog_format(value, &mut emit) {
                    emit(Error, message);
                    continue;
                }
            }
            match line {
                Line::Malformed(s) => emit(Error, format!("Malformed: {s}")),
                Line::Duplicate(s) => emit(Error, format!("Duplicated: {s}")),
                Line::Invalid { k, .. } if k == "integrity" => {
                    emit(Error, super::error::Error::ExpectedIntegritySource.to_string())
                }
                Line::Invalid { k, .. } if k == "trust" => {
                    emit(Error, super::error::Error::ExpectedTrustBackendList.to_string())
                }
                Line::Invalid { k, .. } if k == "uid" || k == "gid" => emit(
                    Error,
                    format!("{k} requires an account name or an unsigned 32-bit decimal ID"),
                ),
                // Public callers can also construct a DB directly from tokens.
                Line::Valid(ConfigToken::UID(id) | ConfigToken::GID(id))
                    if !super::parse::valid_id(id) => emit(
                        Error,
                        format!("{key} requires an account name or an unsigned 32-bit decimal ID"),
                    ),
                Line::Valid(ConfigToken::WatchFs(names)) if !super::parse::valid_names(names) => {
                    emit(Error, "watch_fs requires a list of filesystem names".into())
                }
                Line::Valid(ConfigToken::UID(_)) if seen.contains("gid") => emit(
                    Warning,
                    "uid overrides the earlier gid. Place gid after uid to select a different group.".into(),
                ),
                Line::Valid(ConfigToken::Integrity(IntegritySource::Ima)) => match target.ima {
                    Some(true) => (),
                    Some(false) => emit(DraftOnly, "The target cannot read IMA extended attributes".into()),
                    None => emit(Info, "The target must provide readable IMA extended attributes".into()),
                },
                Line::Valid(ConfigToken::Trust(backends)) => {
                    if backends.is_empty() {
                        emit(Error, super::error::Error::ExpectedTrustBackendList.to_string());
                    }
                    for backend in backends {
                        let available = match backend {
                            TrustBackend::Rpm => target.rpm,
                            TrustBackend::Deb => target.deb,
                            TrustBackend::File => Some(true),
                        };
                        match available {
                            Some(false) => emit(DraftOnly, format!("{backend} is unavailable on the target")),
                            None if *backend == TrustBackend::Deb => emit(
                                Info,
                                "Confirm that the target daemon was built with debdb support".into(),
                            ),
                            _ => (),
                        }
                    }
                }
                Line::Invalid { k, .. } if k == "db_max_size" => {
                    emit(Error, super::error::Error::ExpectedDatabaseSize.to_string())
                }
                Line::Invalid { k, .. } if k == "decision_threads" => emit(
                    Error,
                    super::error::Error::ExpectedDecisionThreads.to_string(),
                ),
                // DB::from(Vec<Line>) accepts tokens constructed without the parser.
                Line::Valid(
                    ConfigToken::QSize(n)
                    | ConfigToken::SubjCacheSize(n)
                    | ConfigToken::ObjCacheSize(n)
                    | ConfigToken::DoStatReport(n)
                    | ConfigToken::DetailedReport(n)
                    | ConfigToken::ReportInterval(n)
                    | ConfigToken::DbMaxSize(DatabaseSize::FixedMiB(n)),
                ) if u32::try_from(*n).is_err() => {
                    emit(Error, format!("{key} exceeds the unsigned 32-bit limit"));
                }
                Line::Invalid { k, .. } if k == "ignore_mounts" => {
                    emit(Error, super::error::Error::ExpectedIgnoreMounts.to_string());
                }
                Line::Valid(ConfigToken::IgnoreMounts(paths)) => {
                    if !super::parse::valid_ignore_mounts(paths) {
                        emit(Error, super::error::Error::ExpectedIgnoreMounts.to_string());
                        continue;
                    }
                    target.requires("ignore_mounts", (1, 4, 0), &mut emit);
                    if paths.iter().any(|path| path == "/") {
                        emit(Warning, "The root mount / remains monitored".into());
                    }
                    let has_mounts = paths.iter().any(|path| path != "/");
                    ignored_mount_line = has_mounts.then_some(index + 1);
                    if has_mounts {
                        emit(
                            Info,
                            "Only mounts present on the target with noexec can be ignored".into(),
                        );
                    }
                }
                Line::Valid(ConfigToken::DecisionThreads(_)) => {
                    target.requires("decision_threads", (2, 0, 0), &mut emit);
                }
                Line::Invalid { k, .. } if k == "reset_strategy" => emit(
                    Error,
                    super::error::Error::ExpectedResetStrategy.to_string(),
                ),
                Line::Invalid { k, .. } if k == "timing_collection" => emit(
                    Error,
                    super::error::Error::ExpectedTimingCollection.to_string(),
                ),
                Line::Invalid { k, v } => emit(Error, format!("Invalid: {k}={v}")),
                Line::Valid(ConfigToken::DbMaxSize(DatabaseSize::Auto)) => {
                    target.requires("db_max_size = auto", (1, 4, 2), &mut emit);
                }
                Line::Valid(ConfigToken::ReportInterval(_)) => {
                    target.requires("report_interval", (1, 3, 3), &mut emit);
                }
                Line::Valid(ConfigToken::ResetStrategy(_) | ConfigToken::TimingCollection(_)) => {
                    target.requires(key, (1, 5, 0), &mut emit);
                }
                Line::Valid(token) => {
                    if let ConfigToken::AllowFsMark(enabled) = token {
                        filesystem_marks = *enabled;
                    }
                    if let Ok(n) = value.parse::<u32>() {
                        match key {
                            "do_stat_report" | "detailed_report" if n > 1 => {
                                let effect = if key == "do_stat_report" && n > 2 {
                                    "is reset to 1 by the daemon"
                                } else {
                                    "is treated as enabled"
                                };
                                emit(
                                    Warning,
                                    format!("{key}={n} {effect}. Use 0 to disable or 1 to enable."),
                                );
                            }
                            "q_size" if n > 10480 => emit(Warning, "q_size exceeds 10480".into()),
                            "subj_cache_size" if n > 16384 => {
                                emit(Warning, "subj_cache_size exceeds 16384".into())
                            }
                            "obj_cache_size" if n > 32768 => {
                                emit(Warning, "obj_cache_size exceeds 32768".into())
                            }
                            "permissive" if n > 1 => {
                                emit(Warning, format!("{key}={n} is reset to 1"))
                            }
                            "rpm_sha256_only" | "allow_filesystem_mark" if n > 1 => {
                                let condition = if supported.is_none() {
                                    " when supported"
                                } else {
                                    ""
                                };
                                emit(Warning, format!("{key}={n} is reset to 0{condition}"));
                            }
                            _ => (),
                        }
                    }
                }
                _ => (),
            }
        }
        // Check the pair after both assignments, including resets and ignored settings.
        if let (true, Some(line)) = (filesystem_marks, ignored_mount_line) {
            result.push(Diagnostic {
                line,
                severity: Error,
                message: "ignore_mounts conflicts with allow_filesystem_mark = 1".into(),
            });
        }
        if matches!(target.version, Version::Release { major: 2.., .. })
            && !result.iter().any(|item| item.severity == Error)
        {
            super::workers::validate(self, target.workers, &mut result);
        }
        result
    }
}
