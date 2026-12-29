/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::Rec;
use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

pub fn epoch(t: SystemTime) -> f64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or_else(|e| -e.duration().as_secs_f64(), |d| d.as_secs_f64())
}

#[derive(Debug, Default)]
pub struct RecTs {
    /// Cache counters and occupancy can arrive at different times.
    pub timestamps: Vec<f64>,
    pub state_timestamps: Vec<f64>,
    pub resets: Vec<bool>,
    pub allowed_accesses: Vec<Option<u64>>,
    pub denied_accesses: Vec<Option<u64>>,
    pub trust_db_pages_in_use: Vec<Option<u64>>,
    pub subject_cache_size: Vec<Option<u64>>,
    pub subject_slots_in_use: Vec<Option<u64>>,
    pub subject_hits: Vec<Option<u64>>,
    pub subject_misses: Vec<Option<u64>>,
    pub subject_evictions: Vec<Option<u64>>,
    pub object_cache_size: Vec<Option<u64>>,
    pub object_slots_in_use: Vec<Option<u64>>,
    pub object_hits: Vec<Option<u64>>,
    pub object_misses: Vec<Option<u64>>,
    pub object_evictions: Vec<Option<u64>>,
}

impl RecTs {
    pub fn add(&mut self, rec: &Rec, observed: SystemTime) {
        self.state(rec, observed);
        self.metrics(rec, observed);
    }

    fn state(&mut self, rec: &Rec, observed: SystemTime) {
        self.state_timestamps.push(epoch(observed));
        self.allowed_accesses.push(rec.allowed_accesses);
        self.denied_accesses.push(rec.denied_accesses);
        self.trust_db_pages_in_use
            .push(rec.trust_db_pages_in_use.map(|v| v.0));
        self.subject_cache_size
            .push(rec.total_capacity(rec.subject_cache_size));
        self.subject_slots_in_use
            .push(rec.subject_slots_in_use.map(|v| v.0));
        self.object_cache_size
            .push(rec.total_capacity(rec.object_cache_size));
        self.object_slots_in_use
            .push(rec.object_slots_in_use.map(|v| v.0));
    }

    fn metrics(&mut self, rec: &Rec, observed: SystemTime) {
        self.timestamps.push(epoch(observed));
        self.resets.push(rec.reset);
        self.subject_hits.push(rec.subject_hits);
        self.subject_misses.push(rec.subject_misses);
        self.subject_evictions
            .push(rec.subject_evictions.map(|v| v.0));
        self.object_hits.push(rec.object_hits);
        self.object_misses.push(rec.object_misses);
        self.object_evictions
            .push(rec.object_evictions.map(|v| v.0));
    }
}

/// Averages ignore absent values, using a separate denominator per field.
#[derive(Debug, Default)]
pub struct Avg {
    pub count: usize,
    pub q_size: Option<u64>,
    pub inter_thread_max_queue_depth: Option<u64>,
    pub allowed_accesses: Option<u64>,
    pub denied_accesses: Option<u64>,
    pub trust_db_max_pages: Option<u64>,
    pub trust_db_pages_in_use: Option<u64>,
    pub subject_cache_size: Option<u64>,
    pub subject_slots_in_use: Option<u64>,
    pub subject_hits: Option<u64>,
    pub subject_misses: Option<u64>,
    pub subject_evictions: Option<u64>,
    pub object_cache_size: Option<u64>,
    pub object_slots_in_use: Option<u64>,
    pub object_hits: Option<u64>,
    pub object_misses: Option<u64>,
    pub object_evictions: Option<u64>,
}

fn mean(values: impl Iterator<Item = u64>) -> Option<u64> {
    // Even usize::MAX u64 samples fit in u128.
    let (sum, n) = values.fold((0u128, 0u128), |(sum, n), v| (sum + u128::from(v), n + 1));
    sum.checked_div(n).map(|v| v as u64)
}

#[derive(Debug, Default)]
pub struct Db {
    entries: VecDeque<(SystemTime, Rec)>,
}

impl Db {
    pub fn prune(&mut self, now: SystemTime, ttl: Duration) {
        self.entries
            .retain(|(at, _)| now.duration_since(*at).is_ok_and(|age| age < ttl));
    }

    pub fn insert(&mut self, now: SystemTime, rec: Rec) {
        self.entries.push_back((now, rec));
    }

    pub fn pruned_insert(&mut self, now: SystemTime, ttl: Duration, rec: Rec) {
        self.insert(now, rec);
        self.prune(now, ttl);
    }

    fn window(&self, interval: Duration) -> impl Iterator<Item = &(SystemTime, Rec)> + Clone {
        let now = SystemTime::now();
        self.entries
            .iter()
            .filter(move |(at, _)| now.duration_since(*at).is_ok_and(|age| age < interval))
    }

    pub fn avg(&self, interval: Duration) -> Avg {
        let entries = self.window(interval).map(|(_, r)| r);
        let avg = |field: fn(&Rec) -> Option<u64>| mean(entries.clone().filter_map(field));
        Avg {
            count: entries.clone().count(),
            q_size: avg(|r| r.q_size),
            inter_thread_max_queue_depth: avg(|r| r.inter_thread_max_queue_depth),
            allowed_accesses: avg(|r| r.allowed_accesses),
            denied_accesses: avg(|r| r.denied_accesses),
            trust_db_max_pages: avg(|r| r.trust_db_max_pages),
            trust_db_pages_in_use: avg(|r| r.trust_db_pages_in_use.map(|v| v.0)),
            subject_cache_size: avg(|r| r.total_capacity(r.subject_cache_size)),
            subject_slots_in_use: avg(|r| r.subject_slots_in_use.map(|v| v.0)),
            subject_hits: avg(|r| r.subject_hits),
            subject_misses: avg(|r| r.subject_misses),
            subject_evictions: avg(|r| r.subject_evictions.map(|v| v.0)),
            object_cache_size: avg(|r| r.total_capacity(r.object_cache_size)),
            object_slots_in_use: avg(|r| r.object_slots_in_use.map(|v| v.0)),
            object_hits: avg(|r| r.object_hits),
            object_misses: avg(|r| r.object_misses),
            object_evictions: avg(|r| r.object_evictions.map(|v| v.0)),
        }
    }

    pub fn ts(&self, interval: Duration) -> RecTs {
        let mut ts = RecTs::default();
        for (at, rec) in self.window(interval) {
            ts.add(rec, *at);
        }
        ts
    }
}

pub(super) fn starts_window(old: &Rec, new: &Rec) -> bool {
    let changed_reset = old
        .last_metrics_reset
        .as_ref()
        .zip(new.last_metrics_reset.as_ref())
        .is_some_and(|(a, b)| a != b && a != "unavailable" && b != "unavailable");
    let counts = |r: &Rec| {
        [
            r.subject_hits,
            r.subject_misses,
            r.subject_evictions.map(|v| v.0),
            r.object_hits,
            r.object_misses,
            r.object_evictions.map(|v| v.0),
        ]
    };
    changed_reset
        || counts(old)
            .into_iter()
            .zip(counts(new))
            .any(|(a, b)| a.zip(b).is_some_and(|(before, after)| after < before))
}

/// Distinct timelines prevent unrelated state rewrites duplicating a hit count.
#[derive(Default)]
pub(super) struct History {
    pub state: Db,
    pub metrics: Db,
}
impl History {
    pub fn ts(&self) -> RecTs {
        let mut ts = RecTs::default();
        for (at, rec) in &self.state.entries {
            ts.state(rec, rec.state_timestamp.unwrap_or(*at));
        }
        for (at, rec) in &self.metrics.entries {
            ts.metrics(rec, rec.metrics_timestamp.unwrap_or(*at));
        }
        ts
    }
}
