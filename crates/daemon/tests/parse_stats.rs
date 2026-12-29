/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_daemon::stats::{self, Db, Rec, RecTs};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tempfile::tempdir;

const STATE: &str = include_str!("data/state.2");
const METRICS: &str = include_str!("data/metrics.2");
const WAIT: Duration = Duration::from_secs(4);

#[test]
fn combined_report_retains_missing_and_zero() {
    let r = stats::parse("tests/data/state.0").unwrap();
    assert_eq!(r.q_size, Some(800));
    assert_eq!(r.inter_thread_max_queue_depth, Some(2));
    assert_eq!(r.allowed_accesses, Some(10));
    assert_eq!(r.trust_db_max_pages, Some(12800));
    assert_eq!(r.trust_db_pages_in_use, Some((0, Some(0.0))));
    assert_eq!(r.object_hits, Some(4));
    assert_eq!(r.decision_threads, None);
    assert!(!r.per_worker);

    let mut series = RecTs::default();
    series.add(&r, SystemTime::UNIX_EPOCH - Duration::from_secs(1));
    assert_eq!(series.timestamps, [-1.0]);
    assert_eq!(series.trust_db_pages_in_use, [Some(0)]);
}

#[test]
fn legacy_queue_separator_and_large_counts() {
    let dir = tempdir().unwrap();
    let p = dir.path().join("state");
    fs::write(&p, "Inter-thread max queue depth 27\nAllowed accesses: 3000000000\nObject hits: 0\nObject evictions: 2 (200%)\nUnknown label: ignored\n").unwrap();
    let r = stats::parse(p.to_str().unwrap()).unwrap();
    assert_eq!(r.inter_thread_max_queue_depth, Some(27));
    assert_eq!(r.allowed_accesses, Some(3_000_000_000));
    assert_eq!(r.subject_hits, None);
    assert_eq!(r.object_hits, Some(0));
    assert_eq!(r.object_evictions, Some((2, Some(200.0))));
    for invalid in [
        "",
        "Object hits: -1",
        "Allowed accesses: 18446744073709551616",
        "Subject slots in use: 100 (12%garbage)",
        "Object evictions: 5 (NaN%)",
        "Trust database pages in use: 92233720368547758080 (1%)",
    ] {
        fs::write(&p, invalid).unwrap();
        assert!(stats::parse(p.to_str().unwrap()).is_err(), "{invalid}");
    }
}

#[test]
fn split_15_files_do_not_invent_hits() {
    let dir = tempdir().unwrap();
    let p = dir.path().join("state");
    fs::write(&p,"Operating mode:\nPermissive: false\nResource configuration:\nq_size: 800\nSubject cache size: 4099\nResource utilization:\nSubject slots in use: 12 (0%)\n").unwrap();
    let r = stats::parse(p.to_str().unwrap()).unwrap();
    assert_eq!(r.total_capacity(r.subject_cache_size), Some(4099));
    assert_eq!(r.subject_slots_in_use, Some((12, Some(0.0))));
    assert_eq!(r.subject_hits, None);

    let p = dir.path().join("metrics");
    fs::write(&p,"Last metrics reset: never\nDecision outcomes:\nAllowed accesses: 0\nSubject cache effectiveness:\nSubject hits: 11\nSubject misses: 1\nObject hits: 12\n").unwrap();
    let r = stats::parse(p.to_str().unwrap()).unwrap();
    assert_eq!(r.subject_hits, Some(11));
    assert_eq!(r.subject_slots_in_use, None);
    assert_eq!(r.object_hits, Some(12));
    assert_eq!(r.object_misses, None);
}

#[test]
fn worker_reports_preserve_sizes_and_do_not_double_count() {
    let state = stats::parse("tests/data/state.2").unwrap();
    assert!(state.per_worker);
    assert_eq!(state.q_size, Some(800));
    assert_eq!(state.subject_cache_size, Some(4099));
    assert_eq!(state.total_capacity(state.subject_cache_size), Some(8198));
    assert_eq!(state.total_capacity(Some(u64::MAX)), None);
    assert_eq!(state.subject_slots_in_use, Some((82, Some(1.0))));
    assert_eq!(state.subject_hits, None);
    let metrics = stats::parse("tests/data/metrics.2").unwrap();
    assert_eq!(metrics.subject_hits, Some(3_000_000_000));
    assert_eq!(metrics.object_hits, Some(600));
    assert_eq!(metrics.workers[&0]["Object hits"], 240);
    assert_eq!(metrics.workers[&1]["Object hits"], 360);
    assert_eq!(metrics.inter_thread_max_queue_depth, Some(37));
    assert_eq!(metrics.workers[&1]["max queue depth"], 4);
}

#[test]
fn averages_ignore_missing_measurements_and_clock_reversals() {
    let mut db = Db::default();
    assert_eq!(db.avg(WAIT).object_hits, None);
    let rec = Rec {
        object_hits: Some(u64::MAX),
        q_size: Some(800),
        ..Rec::default()
    };
    let now = SystemTime::now();
    db.insert(now, rec.clone());
    db.insert(now, rec);
    db.insert(now, Rec::default());
    db.insert(
        now + Duration::from_secs(60),
        Rec {
            object_hits: Some(0),
            ..Rec::default()
        },
    );
    let avg = db.avg(WAIT);
    assert_eq!(avg.count, 3);
    assert_eq!(avg.object_hits, Some(u64::MAX));
    assert_eq!(avg.q_size, Some(800));
    db.prune(now, Duration::ZERO);
    assert!(db.ts(WAIT).timestamps.is_empty());
}

fn receive(stream: &Receiver<(Rec, RecTs)>) -> (Rec, RecTs) {
    stream.recv_timeout(WAIT).unwrap()
}

#[test]
fn independent_updates_replacement_gaps_and_cancellation() {
    let dir = tempdir().unwrap();
    let state = dir.path().join("state");
    let metrics = dir.path().join("metrics");
    let kill = Arc::new(AtomicBool::new(false));
    let stream = stats::read_reports(
        state.to_str().unwrap(),
        Some(metrics.to_str().unwrap()),
        kill.clone(),
    )
    .unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.error.is_some());
    assert_eq!(ts.subject_hits, [None]);

    fs::write(&state, STATE).unwrap();
    let (r, ts) = receive(&stream);
    assert_eq!(r.subject_hits, None);
    assert_eq!(ts.subject_slots_in_use.last(), Some(&Some(82)));
    assert_eq!(ts.subject_hits, [None]);
    assert!(r.state_timestamp.is_some() && r.metrics_timestamp.is_none());

    fs::write(&metrics, METRICS).unwrap();
    let (r, ts) = receive(&stream);
    assert_eq!(r.error, None);
    assert_eq!(r.allowed_accesses, Some(3_000_000_000));
    assert_eq!(ts.subject_hits, [None, Some(3_000_000_000)]);
    assert_eq!(ts.subject_slots_in_use.len(), 2);
    assert!(!r.reset);

    let replacement = dir.path().join("replacement");
    fs::write(&replacement, STATE.replace("82 (1%)", "90 (1%)")).unwrap();
    fs::rename(&replacement, &state).unwrap();
    let (_, ts) = receive(&stream);
    assert_eq!(ts.subject_slots_in_use.last(), Some(&Some(90)));
    assert_eq!(ts.subject_hits.len(), 2);

    fs::write(
        &replacement,
        METRICS.replace("never", "2026-12-01 12:00:00 +0000"),
    )
    .unwrap();
    fs::rename(&replacement, &metrics).unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.reset);
    assert_eq!(ts.resets, [false, false, true]);
    assert_eq!(
        r.last_metrics_reset.as_deref(),
        Some("2026-12-01 12:00:00 +0000")
    );

    fs::remove_file(&metrics).unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.error.is_some());
    assert_eq!(r.object_hits, None);
    assert_eq!(ts.object_hits.last(), Some(&None));
    assert_eq!(ts.subject_slots_in_use.len(), 3);

    fs::write(&metrics, "Object hits: 90\n").unwrap();
    assert_eq!(receive(&stream).0.object_hits, Some(90));
    fs::write(&metrics, "Object hits: 1\n").unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.reset);
    assert_eq!(ts.timestamps.len(), ts.object_hits.len());
    assert_eq!(ts.state_timestamps.len(), ts.object_slots_in_use.len());

    kill.store(true, Ordering::Release);
    assert!(matches!(
        stream.recv_timeout(WAIT),
        Err(RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn legacy_stream_works_without_a_metrics_file() {
    let dir = tempdir().unwrap();
    let state = dir.path().join("state");
    let metrics = dir.path().join("absent");
    fs::write(&state, include_str!("data/state.0")).unwrap();
    let kill = Arc::new(AtomicBool::new(false));
    let stream = stats::read_reports(
        state.to_str().unwrap(),
        Some(metrics.to_str().unwrap()),
        kill.clone(),
    )
    .unwrap();
    let (r, ts) = receive(&stream);
    assert_eq!(r.error, None);
    assert_eq!(r.object_hits, Some(4));
    assert_eq!(ts.timestamps, ts.state_timestamps);
    kill.store(true, Ordering::Release);
}

#[test]
fn metrics_arrive_first_and_stale_counters_are_withheld_after_restart() {
    let dir = tempdir().unwrap();
    let state = dir.path().join("state");
    let metrics = dir.path().join("metrics");
    fs::write(&metrics, METRICS).unwrap();
    let kill = Arc::new(AtomicBool::new(false));
    let stream = stats::read_reports(
        state.to_str().unwrap(),
        Some(metrics.to_str().unwrap()),
        kill.clone(),
    )
    .unwrap();
    let (r, ts) = receive(&stream);
    assert_eq!(r.object_hits, Some(600));
    assert_eq!(ts.object_slots_in_use, [None]);
    assert!(r.error.is_some());
    fs::write(&state, STATE).unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.error.is_none());
    assert_eq!(ts.object_hits, [Some(600)]);
    assert_eq!(ts.allowed_accesses, [None, Some(3_000_000_000)]);
    assert!(matches!(
        stream.recv_timeout(Duration::from_millis(400)),
        Err(RecvTimeoutError::Timeout)
    ));

    fs::remove_file(&state).unwrap();
    assert!(receive(&stream).0.state_timestamp.is_none());
    fs::write(&state, STATE.replace("PID: 117", "PID: 301")).unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.metrics_timestamp.is_none());
    assert_eq!(ts.object_hits, [Some(600), None]);
    fs::write(&metrics, "Object hits: 610\n").unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.reset);
    assert_eq!(ts.resets, [false, false, true]);
    assert_eq!(ts.object_hits, [Some(600), None, Some(610)]);

    fs::write(&metrics, "").unwrap();
    let (r, ts) = receive(&stream);
    assert!(r.error.is_some());
    assert_eq!(ts.object_hits.last(), Some(&None));
    fs::write(&metrics, "Object hits: 777\n").unwrap();
    assert_eq!(receive(&stream).0.object_hits, Some(777));
    kill.store(true, Ordering::Release);
}
