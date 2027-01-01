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

//! fapolicyd cache statistics, replacing `start_stat_stream` / `Rec.summary` in
//! fapolicy-pyo3 and `stats_feature.py`. The daemon's state file is parsed with
//! `fapolicy_daemon::stats::parse`; samples are kept for five minutes, like the
//! `Db` behind the Python stream.

pub mod chart;
pub mod service;

use std::collections::VecDeque;

use fapolicy_daemon::stats::Rec;

pub use service::StatsService;

/// The report fapolicyd writes (with `do_stat_report = 1`).
pub const STATE_FILE: &str = "/var/run/fapolicyd/fapolicyd.state";
/// How long samples are kept (`ttl` in `stats::read`).
pub const HISTORY_SECONDS: i64 = 300;

/// `Rec.summary()`: the report as the Python page printed it.
pub fn summary(rec: &Rec) -> String {
    [
        format!("q_size: {}", rec.q_size),
        format!(
            "Inter-thread max queue depth: {}",
            rec.inter_thread_max_queue_depth
        ),
        format!("Allowed accesses: {}", rec.allowed_accesses),
        format!("Denied accesses: {}", rec.denied_accesses),
        format!("Trust database max pages: {}", rec.trust_db_max_pages),
        format!(
            "Trust database pages in use: {} ({}%)",
            rec.trust_db_pages_in_use.0, rec.trust_db_pages_in_use.1
        ),
        format!("Subject cache size: {}", rec.subject_cache_size),
        format!(
            "Subject slots in use: {} ({}%)",
            rec.subject_slots_in_use.0, rec.subject_slots_in_use.1
        ),
        format!("Subject hits: {}", rec.subject_hits),
        format!("Subject misses: {}", rec.subject_misses),
        format!(
            "Subject evictions: {} ({}%)",
            rec.subject_evictions.0, rec.subject_evictions.1
        ),
        format!("Object cache size: {}", rec.object_cache_size),
        format!(
            "Object slots in use: {} ({}%)",
            rec.object_slots_in_use.0, rec.object_slots_in_use.1
        ),
        format!("Object hits: {}", rec.object_hits),
        format!("Object misses: {}", rec.object_misses),
        format!(
            "Object evictions: {} ({}%)",
            rec.object_evictions.0, rec.object_evictions.1
        ),
    ]
    .join("\n")
}

/// Samples of the last [`HISTORY_SECONDS`], oldest first.
#[derive(Debug, Clone, Default)]
pub struct History(VecDeque<(i64, Rec)>);

impl History {
    /// Add a sample taken at `at` (seconds since the epoch) and drop old ones.
    pub fn push(&mut self, at: i64, rec: Rec) {
        self.0.push_back((at, rec));
        while self
            .0
            .front()
            .is_some_and(|(t, _)| at - t >= HISTORY_SECONDS)
        {
            self.0.pop_front();
        }
    }

    pub fn latest(&self) -> Option<&Rec> {
        self.0.back().map(|(_, rec)| rec)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One value over time, as chart points.
    pub fn series(&self, value: impl Fn(&Rec) -> i32) -> Vec<(f64, f64)> {
        self.0
            .iter()
            .map(|(t, rec)| (*t as f64, f64::from(value(rec))))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "Permissive: false
q_size: 640
Inter-thread max queue depth: 3
Allowed accesses: 1200
Denied accesses: 4
Trust database max pages: 14848
Trust database pages in use: 9542 (64%)

Subject cache size: 1549
Subject slots in use: 1549 (100%)
Subject hits: 1173
Subject misses: 40
Subject evictions: 28 (2%)

Object cache size: 8191
Object slots in use: 750 (9%)
Object hits: 2000
Object misses: 777
Object evictions: 0 (0%)
";

    fn rec() -> Rec {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fapolicyd.state");
        std::fs::write(&path, REPORT).expect("write");
        fapolicy_daemon::stats::parse(path.to_str().expect("utf-8")).expect("parse")
    }

    #[test]
    fn summary_matches_python() {
        let text = summary(&rec());
        assert!(text.starts_with("q_size: 640\nInter-thread max queue depth: 3\n"));
        assert!(text.contains("\nSubject slots in use: 1549 (100%)\n"));
        assert!(text.ends_with("Object evictions: 0 (0%)"));
        assert_eq!(text.lines().count(), 16);
    }

    #[test]
    fn history_keeps_five_minutes() {
        let mut history = History::default();
        let mut r = rec();
        for t in 0..400 {
            r.object_hits = t;
            history.push(i64::from(t), r.clone());
        }
        assert_eq!(history.len(), 300);
        let hits = history.series(|r| r.object_hits);
        assert_eq!(hits.first(), Some(&(100.0, 100.0)));
        assert_eq!(history.latest().map(|r| r.object_hits), Some(399));
    }
}
