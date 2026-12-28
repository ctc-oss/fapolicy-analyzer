/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::conf::config::{
    ConfigToken, DatabaseSize, IntegritySource, ResetStrategy, TimingCollection, TrustBackend,
};
use crate::conf::error::Error;
use crate::conf::error::Error::{
    ExpectedIntegritySource, ExpectedNumber, ExpectedString, ExpectedStringList,
    UnknownTrustBackend,
};

fn parse_number(i: &str) -> Result<usize, Error> {
    // The daemon reads unsigned int, even on 64-bit hosts. Rust's integer
    // parser alone accepts a leading plus sign, which the daemon rejects.
    if !i.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ExpectedNumber);
    }
    i.parse::<u32>()
        .map(|n| n as usize)
        .map_err(|_| ExpectedNumber)
}

pub(super) fn valid_id(value: &str) -> bool {
    if value.starts_with(|c: char| c.is_ascii_digit()) {
        return parse_number(value).is_ok();
    }
    !value.is_empty()
        && !value.starts_with(['+', '-'])
        && !value.contains([':', '/', '=', ','])
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn parse_id(value: &str) -> Result<String, Error> {
    valid_id(value)
        .then(|| value.to_owned())
        .ok_or(ExpectedString)
}

fn parse_trust_backend(i: &str) -> Result<Vec<TrustBackend>, Error> {
    parse_string_list(i)?
        .into_iter()
        .map(|s| match s.as_str() {
            "rpmdb" => Ok(TrustBackend::Rpm),
            "file" => Ok(TrustBackend::File),
            "debdb" => Ok(TrustBackend::Deb),
            _ => Err(UnknownTrustBackend(s)),
        })
        .collect()
}

fn parse_integrity(i: &str) -> Result<IntegritySource, Error> {
    match i.to_ascii_lowercase().as_str() {
        "none" => Ok(IntegritySource::None),
        "size" => Ok(IntegritySource::Size),
        "ima" => Ok(IntegritySource::Ima),
        "sha256" => Ok(IntegritySource::Sha256),
        _ => Err(ExpectedIntegritySource),
    }
}

pub(super) fn valid_ignore_mounts(paths: &[String]) -> bool {
    paths.iter().all(|p| p.starts_with('/') && !p.contains(','))
}

fn parse_ignore_mounts(value: &str) -> Result<Vec<String>, Error> {
    // The daemon skips empty comma fields and trims each mount point.
    let paths: Vec<_> = value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if value.is_empty() || !valid_ignore_mounts(&paths) {
        return Err(Error::ExpectedIgnoreMounts);
    }
    Ok(paths)
}

fn parse_reset_strategy(value: &str) -> Result<ResetStrategy, Error> {
    if value.eq_ignore_ascii_case("never") {
        Ok(ResetStrategy::Never)
    } else if value.eq_ignore_ascii_case("auto") {
        Ok(ResetStrategy::Auto)
    } else if value.eq_ignore_ascii_case("manual") {
        Ok(ResetStrategy::Manual)
    } else {
        Err(Error::ExpectedResetStrategy)
    }
}

fn parse_timing_collection(value: &str) -> Result<TimingCollection, Error> {
    if value.eq_ignore_ascii_case("off") {
        Ok(TimingCollection::Off)
    } else if value.eq_ignore_ascii_case("manual") {
        Ok(TimingCollection::Manual)
    } else {
        Err(Error::ExpectedTimingCollection)
    }
}

pub(super) const MAX_SYSLOG_FIELDS: usize = 21;

/// policy.c checks for a colon before splitting with strtok_r. Empty tokens
/// are skipped. Each colon token counts toward the limit.
pub(super) fn syslog_fields(value: &str) -> Result<impl Iterator<Item = &str>, String> {
    if !value.contains(':') {
        return Err("syslog_format requires a ':' between subject and object fields".into());
    }
    let fields = value.split(',').filter(|s| !s.is_empty());
    let mut object = false;
    for field in fields.clone().take(MAX_SYSLOG_FIELDS) {
        match (object, field) {
            (_, ":") => object = true,
            (_, "rule" | "dec" | "perm" | "trust") => (),
            (false, "auid" | "uid" | "sessionid" | "pid" | "ppid" | "gid" | "comm" | "exe") => (),
            (true, "path" | "dir" | "device" | "ftype" | "sha256hash" | "filehash" | "mode") => (),
            _ => {
                let side = if object { "object" } else { "subject" };
                return Err(format!("Invalid syslog_format {side} field '{field}'"));
            }
        }
    }
    Ok(fields)
}

pub(super) fn valid_names(values: &[String]) -> bool {
    !values.is_empty()
        && values.iter().all(|name| {
            !name.is_empty()
                && !name.contains(['=', '/', ','])
                && !name.chars().any(|c| c.is_whitespace() || c.is_control())
        })
}

// The daemon uses strtok_r for both trust and watch_fs. Preserve the
// original separators in DB::text, but only keep nonempty names here.
fn parse_string_list(i: &str) -> Result<Vec<String>, Error> {
    let values: Vec<_> = i
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if !valid_names(&values) {
        return Err(ExpectedStringList);
    }
    Ok(values)
}

pub(crate) fn token(i: &str) -> Result<ConfigToken, (&str, &str, Error)> {
    use ConfigToken::*;
    match i.split_once('=') {
        None | Some(("", _)) => Err((i, i, Error::MalformedConfig)),
        Some((lhs, rhs)) => {
            let lhs = lhs.trim();
            let rhs = rhs.trim();
            match lhs {
                // bools
                "permissive" => parse_number(rhs)
                    .map(|n| Permissive(n != 0))
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "rpm_sha256_only" => parse_number(rhs)
                    .map(|n| RpmSha256Only(n == 1))
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "allow_filesystem_mark" => parse_number(rhs)
                    .map(|n| AllowFsMark(n == 1))
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                // numbers
                "do_stat_report" => parse_number(rhs)
                    .map(DoStatReport)
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "detailed_report" => parse_number(rhs)
                    .map(DetailedReport)
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "report_interval" => parse_number(rhs)
                    .map(ReportInterval)
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "nice_val" => parse_number(rhs)
                    .and_then(|n| {
                        if n <= 20 {
                            Ok(NiceVal(n))
                        } else {
                            Err(ExpectedNumber)
                        }
                    })
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "decision_threads" => parse_number(rhs)
                    .ok()
                    .filter(|n| (1..=32).contains(n))
                    .map(DecisionThreads)
                    .ok_or((lhs, rhs, Error::ExpectedDecisionThreads)),
                "q_size" => parse_number(rhs)
                    .map(QSize)
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "db_max_size" if rhs == "auto" => Ok(DbMaxSize(DatabaseSize::Auto)),
                "db_max_size" => parse_number(rhs)
                    .map(|mib| DbMaxSize(DatabaseSize::FixedMiB(mib)))
                    .map_err(|_| (lhs, rhs, Error::ExpectedDatabaseSize)),
                "subj_cache_size" => parse_number(rhs)
                    .map(SubjCacheSize)
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                "obj_cache_size" => parse_number(rhs)
                    .map(ObjCacheSize)
                    .map_err(|_| (lhs, rhs, ExpectedNumber)),
                // strings
                "watch_fs" => parse_string_list(rhs)
                    .map(WatchFs)
                    .map_err(|_| (lhs, rhs, ExpectedStringList)),
                "syslog_format" => syslog_fields(rhs)
                    .map(|fields| SyslogFormat(fields.map(str::to_owned).collect()))
                    .map_err(|_| (lhs, rhs, ExpectedStringList)),
                "uid" => parse_id(rhs)
                    .map(UID)
                    .map_err(|_| (lhs, rhs, ExpectedString)),
                "gid" => parse_id(rhs)
                    .map(GID)
                    .map_err(|_| (lhs, rhs, ExpectedString)),
                // typed
                "trust" => parse_trust_backend(rhs)
                    .map(Trust)
                    .map_err(|e| (lhs, rhs, e)),
                "integrity" => parse_integrity(rhs)
                    .map(Integrity)
                    .map_err(|e| (lhs, rhs, e)),
                "reset_strategy" => parse_reset_strategy(rhs)
                    .map(ResetStrategy)
                    .map_err(|e| (lhs, rhs, e)),
                "timing_collection" => parse_timing_collection(rhs)
                    .map(TimingCollection)
                    .map_err(|e| (lhs, rhs, e)),
                "ignore_mounts" => parse_ignore_mounts(rhs)
                    .map(IgnoreMounts)
                    .map_err(|e| (lhs, rhs, e)),
                unsupported => Err((unsupported, rhs, Error::InvalidLhs(unsupported.to_string()))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use assert_matches::assert_matches;

    use crate::conf::config::ConfigToken::*;
    use crate::conf::error::Error;
    use crate::conf::parse::token;

    #[test]
    fn test_p2_malformed_config() {
        assert_matches!(token(""), Err(("", "", Error::MalformedConfig)));
        assert_matches!(token("foo"), Err(("foo", "foo", Error::MalformedConfig)));
        assert_matches!(token("foo="), Err(("foo", "", Error::InvalidLhs(_))));
        assert_matches!(token("=foo"), Err(("=foo", "=foo", Error::MalformedConfig)));
    }

    #[test]
    fn test_p2_permissive() {
        assert_matches!(token("permissive=0"), Ok(Permissive(false)));
        assert_matches!(token("permissive=1"), Ok(Permissive(true)));
        assert_matches!(
            token("permissive=foo"),
            Err(("permissive", "foo", Error::ExpectedNumber))
        );
    }

    #[test]
    fn test_p2_nice_val() {
        assert_matches!(
            token("nice_val="),
            Err(("nice_val", "", Error::ExpectedNumber))
        );
        assert_matches!(token("nice_val=0"), Ok(NiceVal(0)));
        assert_matches!(token("nice_val=14"), Ok(NiceVal(14)));
        assert_matches!(
            token("nice_val=foo"),
            Err(("nice_val", "foo", Error::ExpectedNumber))
        );
    }

    #[test]
    fn test_p2_watch_fs() {
        assert!(token("watch_fs=").is_err());
        assert_matches!(token("watch_fs=ext2"), Ok(WatchFs(v)) if v.len() == 1);
        assert_matches!(
            token("watch_fs=ext2,ext3"),
            Ok(WatchFs(v)) if v.len() == 2
        );
    }

    #[test]
    fn test_p2_trust_sources() {
        assert!(token("trust=").is_err());
        assert_matches!(token("trust=rpmdb"), Ok(Trust(v)) if v.len() == 1);
        assert_matches!(token("trust=rpmdb,file"), Ok(Trust(v)) if v.len() == 2);
    }
}
