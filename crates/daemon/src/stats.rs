/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Cache data from combined state reports and independent state/metrics files.

mod history;
mod stream;
pub use history::{epoch, Avg, Db, RecTs};
pub use stream::{read, read_reports};

use crate::error::Error::{self, ParseStatsError};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::time::SystemTime;

/// A count with an optional percentage printed by the daemon. Evictions
/// relative to hits can exceed 100%. Keep the count even without a ratio.
pub type Usage = (u64, Option<f64>);

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Rec {
    pub permissive: Option<bool>,
    pub daemon_pid: Option<u64>,
    pub decision_threads: Option<u64>,
    pub q_size: Option<u64>,
    pub inter_thread_max_queue_depth: Option<u64>,
    pub allowed_accesses: Option<u64>,
    pub denied_accesses: Option<u64>,
    pub trust_db_max_pages: Option<u64>,
    pub trust_db_pages_in_use: Option<Usage>,
    pub subject_cache_size: Option<u64>,
    pub subject_slots_in_use: Option<Usage>,
    pub subject_hits: Option<u64>,
    pub subject_misses: Option<u64>,
    pub subject_collisions: Option<u64>,
    pub subject_evictions: Option<Usage>,
    pub object_cache_size: Option<u64>,
    pub object_slots_in_use: Option<Usage>,
    pub object_hits: Option<u64>,
    pub object_misses: Option<u64>,
    pub object_collisions: Option<u64>,
    pub object_evictions: Option<Usage>,
    /// Set when the daemon reports queue and cache capacities per worker.
    /// Occupancy and the unprefixed effectiveness counters remain totals.
    pub per_worker: bool,
    pub workers: BTreeMap<u32, BTreeMap<String, u64>>,
    pub last_metrics_reset: Option<String>,
    pub state_timestamp: Option<SystemTime>,
    pub metrics_timestamp: Option<SystemTime>,
    pub reset: bool,
    pub error: Option<String>,
}

impl Rec {
    pub fn total_capacity(&self, size: Option<u64>) -> Option<u64> {
        if self.per_worker {
            size?.checked_mul(self.decision_threads?)
        } else {
            size
        }
    }

    fn has_cache_counters(&self) -> bool {
        self.subject_hits.is_some()
            || self.subject_misses.is_some()
            || self.subject_evictions.is_some()
            || self.object_hits.is_some()
            || self.object_misses.is_some()
            || self.object_evictions.is_some()
    }

    // Headline accesses are repeated in both reports. Preserve the state
    // copy if available. Never add worker breakdowns to published totals.
    fn with_metrics(mut self, metrics: &Self) -> Self {
        self.inter_thread_max_queue_depth = metrics
            .inter_thread_max_queue_depth
            .or(self.inter_thread_max_queue_depth);
        self.allowed_accesses = self.allowed_accesses.or(metrics.allowed_accesses);
        self.denied_accesses = self.denied_accesses.or(metrics.denied_accesses);
        self.subject_hits = metrics.subject_hits;
        self.subject_misses = metrics.subject_misses;
        self.subject_collisions = metrics.subject_collisions;
        self.subject_evictions = metrics.subject_evictions;
        self.object_hits = metrics.object_hits;
        self.object_misses = metrics.object_misses;
        self.object_collisions = metrics.object_collisions;
        self.object_evictions = metrics.object_evictions;
        self.last_metrics_reset
            .clone_from(&metrics.last_metrics_reset);
        self.workers.clone_from(&metrics.workers);
        self
    }
}

fn count(input: &str, key: &str) -> Result<u64, Error> {
    input.parse().map_err(|_| ParseStatsError(key.to_owned()))
}

fn usage(input: &str, key: &str) -> Result<Usage, Error> {
    let Some((value, pct)) = input.split_once(char::is_whitespace) else {
        return Ok((count(input, key)?, None));
    };
    let pct = pct
        .trim()
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix("%)"))
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| ParseStatsError(key.to_owned()))?;
    Ok((count(value, key)?, Some(pct)))
}

pub fn parse(path: &str) -> Result<Rec, Error> {
    parse_report(BufReader::new(File::open(path)?))
}

fn parse_report(reader: impl BufRead) -> Result<Rec, Error> {
    let mut r = Rec::default();
    for line in reader.lines() {
        let line = line?;
        let line = line.trim();
        // The earliest 1.3 reports omit the colon before queue depth.
        let (key, value) = if let Some((k, v)) = line.split_once(':') {
            (k.trim(), v.trim())
        } else if let Some(v) = line.strip_prefix("Inter-thread max queue depth ") {
            ("Inter-thread max queue depth", v.trim())
        } else {
            continue;
        };
        let number = || count(value, key).map(Some);
        let ratio = || usage(value, key).map(Some);
        if let Some((id, field)) = key
            .strip_prefix("Decision worker ")
            .and_then(|s| s.split_once(' '))
        {
            let value = match field {
                "Subject hits" | "Object hits" | "Subject misses" | "Object misses"
                | "Subject collisions" | "Object collisions" | "max queue depth" => {
                    count(value, key)?
                }
                "Subject evictions" | "Object evictions" => usage(value, key)?.0,
                _ => continue,
            };
            let id = id.parse().map_err(|_| ParseStatsError(key.to_owned()))?;
            r.workers
                .entry(id)
                .or_default()
                .insert(field.to_owned(), value);
            continue;
        }
        let label = match key.strip_prefix("Per worker ") {
            Some(size @ ("q_size" | "Subject cache size" | "Object cache size")) => {
                r.per_worker = true;
                size
            }
            Some(_) => continue,
            None => key,
        };
        match label {
            "Permissive" => {
                r.permissive = Some(value.parse().map_err(|_| ParseStatsError(key.to_owned()))?)
            }
            "Daemon PID" => r.daemon_pid = number()?,
            "decision_threads" => r.decision_threads = number()?,
            "q_size" => r.q_size = number()?,
            "Inter-thread max queue depth" => r.inter_thread_max_queue_depth = number()?,
            "Allowed accesses" => r.allowed_accesses = number()?,
            "Denied accesses" => r.denied_accesses = number()?,
            "Trust database max pages" => r.trust_db_max_pages = number()?,
            "Trust database pages in use" => r.trust_db_pages_in_use = ratio()?,
            "Subject cache size" => r.subject_cache_size = number()?,
            "Subject slots in use" => r.subject_slots_in_use = ratio()?,
            "Subject hits" => r.subject_hits = number()?,
            "Subject misses" => r.subject_misses = number()?,
            "Subject collisions" => r.subject_collisions = number()?,
            "Subject evictions" => r.subject_evictions = ratio()?,
            "Object cache size" => r.object_cache_size = number()?,
            "Object slots in use" => r.object_slots_in_use = ratio()?,
            "Object hits" => r.object_hits = number()?,
            "Object misses" => r.object_misses = number()?,
            "Object collisions" => r.object_collisions = number()?,
            "Object evictions" => r.object_evictions = ratio()?,
            "Last metrics reset" if !value.is_empty() => {
                r.last_metrics_reset = Some(value.to_owned())
            }
            _ => continue,
        }
    }
    if r == Rec::default() {
        return Err(ParseStatsError("no recognized report fields".into()));
    }
    Ok(r)
}
