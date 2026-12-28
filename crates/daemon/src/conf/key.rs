/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::fmt::{Display, Formatter};

#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Key {
    Permissive,
    NiceVal,
    QSize,
    DecisionThreads,
    UID,
    GID,
    DoStatReport,
    DetailedReport,
    DbMaxSize,
    SubjCacheSize,
    ObjCacheSize,
    WatchFs,
    Trust,
    Integrity,
    SyslogFormat,
    RpmSha256Only,
    AllowFsMark,
    ReportInterval,
    ResetStrategy,
    TimingCollection,
    IgnoreMounts,
}

impl Display for Key {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        use Key::*;
        match self {
            Permissive => f.write_str("permissive"),
            NiceVal => f.write_str("nice_val"),
            QSize => f.write_str("q_size"),
            DecisionThreads => f.write_str("decision_threads"),
            UID => f.write_str("uid"),
            GID => f.write_str("gid"),
            DoStatReport => f.write_str("do_stat_report"),
            DetailedReport => f.write_str("detailed_report"),
            DbMaxSize => f.write_str("db_max_size"),
            SubjCacheSize => f.write_str("subj_cache_size"),
            ObjCacheSize => f.write_str("obj_cache_size"),
            WatchFs => f.write_str("watch_fs"),
            Trust => f.write_str("trust"),
            Integrity => f.write_str("integrity"),
            SyslogFormat => f.write_str("syslog_format"),
            RpmSha256Only => f.write_str("rpm_sha256_only"),
            AllowFsMark => f.write_str("allow_filesystem_mark"),
            ReportInterval => f.write_str("report_interval"),
            ResetStrategy => f.write_str("reset_strategy"),
            TimingCollection => f.write_str("timing_collection"),
            IgnoreMounts => f.write_str("ignore_mounts"),
        }
    }
}
