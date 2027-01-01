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

//! Cache reports from fapolicyd. The daemon crate owns the report parser,
//! the state and metrics timelines, and the five-minute retention window.

pub mod chart;
pub mod series;
pub mod service;

use fapolicy_daemon::stats::{Rec, Usage};

pub use service::StatsService;

pub const STATE_FILE: &str = "/run/fapolicyd/fapolicyd.state";

fn count(value: Option<u64>) -> String {
    value.map_or_else(|| "—".to_owned(), |n| n.to_string())
}

fn usage(value: Option<Usage>) -> String {
    match value {
        Some((n, Some(pct))) => format!("{n} ({pct}%)"),
        Some((n, None)) => n.to_string(),
        None => "—".to_owned(),
    }
}

/// Match PyO3's Rec.summary(). A missing report can coexist with valid data
/// from the other file, so include its error alongside the available values.
pub fn summary(rec: &Rec) -> String {
    let scope = if rec.per_worker { "Per worker " } else { "" };
    let mut lines = vec![
        format!("Decision threads: {}", count(rec.decision_threads)),
        format!("{scope}q_size: {}", count(rec.q_size)),
        format!(
            "Inter-thread max queue depth: {}",
            count(rec.inter_thread_max_queue_depth)
        ),
        format!("Allowed accesses: {}", count(rec.allowed_accesses)),
        format!("Denied accesses: {}", count(rec.denied_accesses)),
        format!(
            "Trust database max pages: {}",
            count(rec.trust_db_max_pages)
        ),
        format!(
            "Trust database pages in use: {}",
            usage(rec.trust_db_pages_in_use)
        ),
        format!(
            "{scope}Subject cache size: {}",
            count(rec.subject_cache_size)
        ),
        format!("Subject slots in use: {}", usage(rec.subject_slots_in_use)),
        format!("Subject hits: {}", count(rec.subject_hits)),
        format!("Subject misses: {}", count(rec.subject_misses)),
        format!("Subject evictions: {}", usage(rec.subject_evictions)),
        format!("{scope}Object cache size: {}", count(rec.object_cache_size)),
        format!("Object slots in use: {}", usage(rec.object_slots_in_use)),
        format!("Object hits: {}", count(rec.object_hits)),
        format!("Object misses: {}", count(rec.object_misses)),
        format!("Object evictions: {}", usage(rec.object_evictions)),
    ];
    if rec.per_worker {
        lines.push(format!(
            "Total Subject cache size: {}",
            count(rec.total_capacity(rec.subject_cache_size))
        ));
        lines.push(format!(
            "Total Object cache size: {}",
            count(rec.total_capacity(rec.object_cache_size))
        ));
    }
    if let Some(reset) = &rec.last_metrics_reset {
        lines.push(format!("Last metrics reset: {reset}"));
    }
    if let Some(error) = &rec.error {
        lines.push(error.clone());
    }
    // The reset description is free-form report text. Preserve its suffix and
    // the diagnostic below it when a damaged report contains an embedded NUL.
    lines.join("\n").replace('\0', "�")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_matches_python() {
        let rec = Rec {
            q_size: Some(640),
            inter_thread_max_queue_depth: Some(3),
            allowed_accesses: Some(u64::MAX),
            denied_accesses: Some(0),
            subject_slots_in_use: Some((1549, Some(100.0))),
            subject_evictions: Some((9, None)),
            object_hits: Some(3_000_000_000),
            object_evictions: Some((0, Some(0.0))),
            ..Rec::default()
        };
        assert_eq!(
            summary(&rec),
            "Decision threads: —
q_size: 640
Inter-thread max queue depth: 3
Allowed accesses: 18446744073709551615
Denied accesses: 0
Trust database max pages: —
Trust database pages in use: —
Subject cache size: —
Subject slots in use: 1549 (100%)
Subject hits: —
Subject misses: —
Subject evictions: 9
Object cache size: —
Object slots in use: —
Object hits: 3000000000
Object misses: —
Object evictions: 0 (0%)"
        );
    }

    #[test]
    fn worker_capacities_and_partial_reports() {
        let rec = Rec {
            per_worker: true,
            decision_threads: Some(2),
            q_size: Some(800),
            subject_cache_size: Some(4099),
            object_cache_size: Some(u64::MAX),
            subject_slots_in_use: Some((41, Some(0.5))),
            last_metrics_reset: Some("never".into()),
            error: Some("missing report".into()),
            ..Rec::default()
        };
        let text = summary(&rec);
        assert!(text.starts_with("Decision threads: 2\nPer worker q_size: 800\n"));
        assert!(
            text.contains("Per worker Subject cache size: 4099\nSubject slots in use: 41 (0.5%)")
        );
        assert!(text.ends_with("Total Subject cache size: 8198\nTotal Object cache size: —\nLast metrics reset: never\nmissing report"));
    }

    #[test]
    fn damaged_reset_text_cannot_hide_an_error_in_the_summary() {
        let rec = Rec {
            last_metrics_reset: Some("before\0after".into()),
            error: Some("state unavailable".into()),
            ..Default::default()
        };
        assert!(summary(&rec).ends_with("Last metrics reset: before�after\nstate unavailable"));
    }
}
