/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::conf::key::Key;
use crate::conf::{Line, DB};
use crate::fapolicyd::Version;
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrustBackend {
    Rpm,
    File,
    Deb,
}

impl Display for TrustBackend {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            TrustBackend::Rpm => f.write_str("rpmdb"),
            TrustBackend::File => f.write_str("file"),
            TrustBackend::Deb => f.write_str("debdb"),
        }
    }
}

impl TrustBackend {
    fn defaults() -> Vec<Self> {
        vec![Self::Rpm, Self::File]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum IntegritySource {
    None,
    Size,
    Ima,
    Sha256,
}

impl Display for IntegritySource {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            IntegritySource::None => f.write_str("none"),
            IntegritySource::Size => f.write_str("size"),
            IntegritySource::Ima => f.write_str("ima"),
            IntegritySource::Sha256 => f.write_str("sha256"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatabaseSize {
    Auto,
    FixedMiB(usize),
}

impl Display for DatabaseSize {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auto => f.write_str("auto"),
            Self::FixedMiB(mib) => write!(f, "{mib}"),
        }
    }
}

/// Configured reset policy. Editing this setting never resets counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResetStrategy {
    Never,
    Auto,
    Manual,
}

impl Display for ResetStrategy {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Never => "never",
            Self::Auto => "auto",
            Self::Manual => "manual",
        })
    }
}

/// Manual mode permits timing requests. It does not indicate an active run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimingCollection {
    Off,
    Manual,
}

impl Display for TimingCollection {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Manual => "manual",
        })
    }
}

#[derive(Clone)]
#[non_exhaustive]
pub struct Config {
    pub permissive: Entry<bool>,
    pub nice_val: Entry<usize>,
    pub q_size: Entry<usize>,
    pub decision_threads: Entry<usize>,
    pub uid: Entry<String>,
    /// Effective group after applying assignments in file order. A named
    /// user's primary group is unresolved until the target looks it up.
    pub gid: Entry<String>,
    /// Configured shutdown report value, before the daemon resets values above 2.
    pub do_stat_report: Entry<usize>,
    pub detailed_report: Entry<usize>,
    pub db_max_size: Entry<DatabaseSize>,
    pub subj_cache_size: Entry<usize>,
    pub obj_cache_size: Entry<usize>,
    pub watch_fs: Entry<Vec<String>>,
    pub trust: Entry<Vec<TrustBackend>>,
    pub integrity: Entry<IntegritySource>,
    pub syslog_format: Entry<Vec<String>>,
    pub rpm_sha256_only: Entry<bool>,
    pub allow_filesystem_mark: Entry<bool>,
    /// Seconds between periodic reports. Zero disables the timer.
    pub report_interval: Entry<usize>,
    pub reset_strategy: Entry<ResetStrategy>,
    pub timing_collection: Entry<TimingCollection>,
    pub ignore_mounts: Entry<Vec<String>>,
}

impl From<&DB> for Config {
    fn from(value: &DB) -> Self {
        let mut cfg = Config::empty();
        for line in value.iter() {
            match line {
                Line::Valid(tok) => cfg.apply_ok(tok.clone()),
                Line::Invalid { k, v } => cfg.apply_err(k, v),
                Line::Duplicate(tok) => cfg.apply_ok(tok.clone()),
                _ => {}
            }
        }
        cfg
    }
}

impl Config {
    /// Shipped template settings for a new configuration. Reading an existing
    /// file starts with `empty()` so missing settings and overrides survive.
    pub fn template_for(version: &Version) -> Option<Self> {
        use DatabaseSize::{Auto, FixedMiB};
        use Entry::Valid;
        let Version::Release {
            major,
            minor,
            patch,
        } = *version
        else {
            return None;
        };
        let release = (major, minor, patch);
        if release < (1, 3, 0) {
            return None;
        }
        Some(Self {
            q_size: Valid(if release < (1, 3, 2) { 640 } else { 800 }),
            decision_threads: if release >= (2, 0, 0) {
                Valid(1)
            } else {
                Entry::Missing
            },
            db_max_size: Valid(if release < (1, 3, 5) {
                FixedMiB(50)
            } else if release < (1, 6, 0) {
                FixedMiB(100)
            } else {
                Auto
            }),
            subj_cache_size: Valid(if release < (1, 3, 6) { 1549 } else { 4099 }),
            report_interval: if release >= (1, 3, 3) {
                Valid(0)
            } else {
                Entry::Missing
            },
            reset_strategy: if release >= (1, 5, 0) {
                Valid(ResetStrategy::Never)
            } else {
                Entry::Missing
            },
            timing_collection: if release >= (1, 5, 0) {
                Valid(TimingCollection::Off)
            } else {
                Entry::Missing
            },
            ..Self::default()
        })
    }

    pub fn empty() -> Self {
        use Entry::Missing;
        Self {
            permissive: Missing,
            nice_val: Missing,
            q_size: Missing,
            decision_threads: Missing,
            uid: Missing,
            gid: Missing,
            do_stat_report: Missing,
            detailed_report: Missing,
            db_max_size: Missing,
            subj_cache_size: Missing,
            obj_cache_size: Missing,
            watch_fs: Missing,
            trust: Missing,
            integrity: Missing,
            syslog_format: Missing,
            rpm_sha256_only: Missing,
            allow_filesystem_mark: Missing,
            report_interval: Missing,
            reset_strategy: Missing,
            timing_collection: Missing,
            ignore_mounts: Missing,
        }
    }

    pub fn apply_ok(&mut self, tok: ConfigToken) {
        use ConfigToken::*;
        use Entry::Valid;
        match tok {
            Permissive(v) => self.permissive = Valid(v),
            NiceVal(v) => self.nice_val = Valid(v),
            QSize(v) => self.q_size = Valid(v),
            DecisionThreads(v) => self.decision_threads = Valid(v),
            UID(v) => {
                // uid_parser assigns both IDs. Never resolve a target account
                // against the editor's own password database.
                self.gid = match v.parse::<u32>() {
                    Ok(id) => Valid(id.to_string()),
                    Err(_) => Entry::Missing,
                };
                self.uid = Valid(v);
            }
            GID(v) => self.gid = Valid(v),
            DoStatReport(v) => self.do_stat_report = Valid(v),
            DetailedReport(v) => self.detailed_report = Valid(v),
            DbMaxSize(v) => self.db_max_size = Valid(v),
            SubjCacheSize(v) => self.subj_cache_size = Valid(v),
            ObjCacheSize(v) => self.obj_cache_size = Valid(v),
            WatchFs(v) => self.watch_fs = Valid(v),
            Trust(v) => self.trust = Valid(v),
            Integrity(v) => self.integrity = Valid(v),
            SyslogFormat(v) => self.syslog_format = Valid(v),
            RpmSha256Only(v) => self.rpm_sha256_only = Valid(v),
            AllowFsMark(v) => self.allow_filesystem_mark = Valid(v),
            ReportInterval(v) => self.report_interval = Valid(v),
            ResetStrategy(v) => self.reset_strategy = Valid(v),
            TimingCollection(v) => self.timing_collection = Valid(v),
            IgnoreMounts(v) => self.ignore_mounts = Valid(v),
        }
    }

    pub fn apply_err(&mut self, k: &str, v: &str) {
        use Entry::Invalid;
        match k {
            "permissive" => self.permissive = Invalid(v.to_string()),
            "nice_val" => self.nice_val = Invalid(v.to_string()),
            "q_size" => self.q_size = Invalid(v.to_string()),
            "decision_threads" => self.decision_threads = Invalid(v.to_string()),
            "uid" => self.uid = Invalid(v.to_string()),
            "gid" => self.gid = Invalid(v.to_string()),
            "do_stat_report" => self.do_stat_report = Invalid(v.to_string()),
            "detailed_report" => self.detailed_report = Invalid(v.to_string()),
            "db_max_size" => self.db_max_size = Invalid(v.to_string()),
            "subj_cache_size" => self.subj_cache_size = Invalid(v.to_string()),
            "obj_cache_size" => self.obj_cache_size = Invalid(v.to_string()),
            "watch_fs" => self.watch_fs = Invalid(v.to_string()),
            "trust" => self.trust = Invalid(v.to_string()),
            "integrity" => self.integrity = Invalid(v.to_string()),
            "syslog_format" => self.syslog_format = Invalid(v.to_string()),
            "rpm_sha256_only" => self.rpm_sha256_only = Invalid(v.to_string()),
            "allow_filesystem_mark" => self.allow_filesystem_mark = Invalid(v.to_string()),
            "report_interval" => self.report_interval = Invalid(v.to_string()),
            "reset_strategy" => self.reset_strategy = Invalid(v.to_string()),
            "timing_collection" => self.timing_collection = Invalid(v.to_string()),
            "ignore_mounts" => self.ignore_mounts = Invalid(v.to_string()),
            _unsupported => {}
        }
    }
}

#[derive(Clone, Debug)]
pub enum Entry<T> {
    Valid(T),
    Invalid(String),
    Missing,
    Duplicated,
}

impl<T> Entry<T> {
    pub fn get(&self) -> Option<&T> {
        match self {
            Entry::Valid(v) => Some(v),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ConfigToken {
    Permissive(bool),
    NiceVal(usize),
    QSize(usize),
    DecisionThreads(usize),
    UID(String),
    GID(String),
    DoStatReport(usize),
    DetailedReport(usize),
    DbMaxSize(DatabaseSize),
    SubjCacheSize(usize),
    ObjCacheSize(usize),
    WatchFs(Vec<String>),
    Trust(Vec<TrustBackend>),
    Integrity(IntegritySource),
    SyslogFormat(Vec<String>),
    RpmSha256Only(bool),
    AllowFsMark(bool),
    ReportInterval(usize),
    ResetStrategy(ResetStrategy),
    TimingCollection(TimingCollection),
    IgnoreMounts(Vec<String>),
}

impl Default for Config {
    fn default() -> Self {
        use Entry::Valid;
        Self {
            permissive: Valid(false),
            nice_val: Valid(14),
            q_size: Valid(800),
            decision_threads: Entry::Missing,
            uid: Valid("fapolicyd".to_string()),
            gid: Valid("fapolicyd".to_string()),
            do_stat_report: Valid(1),
            detailed_report: Valid(1),
            db_max_size: Valid(DatabaseSize::FixedMiB(50)),
            subj_cache_size: Valid(1549),
            obj_cache_size: Valid(8191),
            watch_fs: Valid(
                "ext2,ext3,ext4,tmpfs,xfs,vfat,iso9660,btrfs"
                    .split(',')
                    .map(|s| s.to_string())
                    .collect(),
            ),
            trust: Valid(TrustBackend::defaults()),
            integrity: Valid(IntegritySource::None),
            syslog_format: Valid(
                "rule,dec,perm,auid,pid,exe,:,path,ftype,trust"
                    .split(',')
                    .map(|s| s.to_string())
                    .collect(),
            ),
            rpm_sha256_only: Valid(false),
            allow_filesystem_mark: Valid(false),
            report_interval: Entry::Missing,
            reset_strategy: Entry::Missing,
            timing_collection: Entry::Missing,
            ignore_mounts: Entry::Missing,
        }
    }
}

fn bstr(b: &bool) -> &str {
    if *b {
        "1"
    } else {
        "0"
    }
}

impl Display for ConfigToken {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        use ConfigToken::*;
        match self {
            Permissive(v) => f.write_fmt(format_args!("{} = {}", Key::Permissive, bstr(v))),
            NiceVal(v) => f.write_fmt(format_args!("{} = {}", Key::NiceVal, v)),
            QSize(v) => f.write_fmt(format_args!("{} = {}", Key::QSize, v)),
            DecisionThreads(v) => write!(f, "{} = {v}", Key::DecisionThreads),
            UID(v) => f.write_fmt(format_args!("{} = {}", Key::UID, v)),
            GID(v) => f.write_fmt(format_args!("{} = {}", Key::GID, v)),
            DoStatReport(v) => f.write_fmt(format_args!("{} = {}", Key::DoStatReport, v)),
            DetailedReport(v) => f.write_fmt(format_args!("{} = {}", Key::DetailedReport, v)),
            DbMaxSize(v) => f.write_fmt(format_args!("{} = {}", Key::DbMaxSize, v)),
            SubjCacheSize(v) => f.write_fmt(format_args!("{} = {}", Key::SubjCacheSize, v)),
            ObjCacheSize(v) => f.write_fmt(format_args!("{} = {}", Key::ObjCacheSize, v)),
            WatchFs(v) => f.write_fmt(format_args!("{} = {}", Key::WatchFs, v.join(","))),
            Trust(v) => f.write_fmt(format_args!(
                "{} = {}",
                Key::Trust,
                v.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<String>>()
                    .join(",")
            )),
            Integrity(v) => f.write_fmt(format_args!("{} = {}", Key::Integrity, v)),
            SyslogFormat(v) => f.write_fmt(format_args!("{} = {}", Key::SyslogFormat, v.join(","))),
            RpmSha256Only(v) => f.write_fmt(format_args!("{} = {}", Key::RpmSha256Only, bstr(v))),
            AllowFsMark(v) => f.write_fmt(format_args!("{} = {}", Key::AllowFsMark, bstr(v))),
            ReportInterval(v) => f.write_fmt(format_args!("{} = {}", Key::ReportInterval, v)),
            ResetStrategy(v) => write!(f, "{} = {v}", Key::ResetStrategy),
            TimingCollection(v) => write!(f, "{} = {v}", Key::TimingCollection),
            // nv_split requires a value even when there are no entries.
            IgnoreMounts(v) if v.is_empty() => write!(f, "{} = ,", Key::IgnoreMounts),
            IgnoreMounts(v) => write!(f, "{} = {}", Key::IgnoreMounts, v.join(",")),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::conf::config::ConfigToken::*;
    use crate::conf::config::{DatabaseSize, IntegritySource, TrustBackend};

    #[test]
    fn permissive_format() {
        assert_eq!(Permissive(false).to_string(), "permissive = 0");
        assert_eq!(Permissive(true).to_string(), "permissive = 1");
    }

    #[test]
    fn nice_val_format() {
        assert_eq!(NiceVal(123).to_string(), "nice_val = 123");
    }

    #[test]
    fn q_size_format() {
        assert_eq!(QSize(123).to_string(), "q_size = 123");
    }

    #[test]
    fn uid_format() {
        assert_eq!(UID("foo".to_string()).to_string(), "uid = foo");
    }

    #[test]
    fn gid_format() {
        assert_eq!(GID("foo".to_string()).to_string(), "gid = foo");
    }

    #[test]
    fn report_settings_format() {
        for n in [0, 1, 2, 60] {
            assert_eq!(DoStatReport(n).to_string(), format!("do_stat_report = {n}"));
            assert_eq!(
                DetailedReport(n).to_string(),
                format!("detailed_report = {n}")
            );
            assert_eq!(
                ReportInterval(n).to_string(),
                format!("report_interval = {n}")
            );
        }
    }

    #[test]
    fn db_max_size_format() {
        assert_eq!(
            DbMaxSize(DatabaseSize::FixedMiB(123)).to_string(),
            "db_max_size = 123"
        );
        assert_eq!(
            DbMaxSize(DatabaseSize::Auto).to_string(),
            "db_max_size = auto"
        );
    }

    #[test]
    fn subj_cache_format() {
        assert_eq!(SubjCacheSize(123).to_string(), "subj_cache_size = 123");
    }

    #[test]
    fn obj_cache_format() {
        assert_eq!(ObjCacheSize(123).to_string(), "obj_cache_size = 123");
    }

    #[test]
    fn watchfs_format() {
        assert_eq!(
            WatchFs(vec!["a,b,c".to_string()]).to_string(),
            "watch_fs = a,b,c"
        );
    }

    #[test]
    fn trust_format() {
        use TrustBackend::*;
        assert_eq!(Trust(vec![File, Rpm]).to_string(), "trust = file,rpmdb");
    }

    #[test]
    fn integrity_format() {
        assert_eq!(
            Integrity(IntegritySource::Sha256).to_string(),
            "integrity = sha256"
        );
    }

    #[test]
    fn syslogformat_format() {
        assert_eq!(
            SyslogFormat(vec!["a,b,c".to_string()]).to_string(),
            "syslog_format = a,b,c"
        );
    }

    #[test]
    fn rpmsha256only_format() {
        assert_eq!(RpmSha256Only(false).to_string(), "rpm_sha256_only = 0");
        assert_eq!(RpmSha256Only(true).to_string(), "rpm_sha256_only = 1");
    }

    #[test]
    fn allow_fsmark_format() {
        assert_eq!(AllowFsMark(false).to_string(), "allow_filesystem_mark = 0");
        assert_eq!(AllowFsMark(true).to_string(), "allow_filesystem_mark = 1");
    }
}
