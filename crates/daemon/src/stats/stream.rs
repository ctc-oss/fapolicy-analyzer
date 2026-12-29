/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use super::{
    history::{starts_window, History},
    parse_report, Rec, RecTs,
};
use crate::error::Error;
use notify::{EventKind, RecursiveMode, Watcher};
use std::fs::{Metadata, OpenOptions};
use std::io::{self, BufReader};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

const TTL: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(250);

#[derive(Default, PartialEq)]
struct Report {
    values: Rec,
    modified: Option<SystemTime>,
    error: Option<String>,
    stamp: Option<FileStamp>,
}

#[derive(PartialEq)]
struct FileStamp {
    device: u64,
    inode: u64,
    change: (i64, i64),
    size: u64,
}

impl From<&Metadata> for FileStamp {
    fn from(m: &Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            change: (m.ctime(), m.ctime_nsec()),
            size: m.len(),
        }
    }
}

fn load(path: &str, old: &Arc<Report>) -> Arc<Report> {
    read_file(path, old).unwrap_or_else(|e| {
        Arc::new(Report {
            error: Some(format!("{path}: {e}")),
            ..Report::default()
        })
    })
}

fn read_file(path: &str, old: &Arc<Report>) -> Result<Arc<Report>, Error> {
    // A path can be replaced while the application is running. Never block
    // the observer waiting for a writer on a FIFO.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let before = file.metadata()?;
    if !before.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "expected a regular file").into());
    }
    // Check permissions on every pass. Skip parsing large rule tables
    // and worker breakdowns when the open report has not changed.
    let stamp = FileStamp::from(&before);
    if old.stamp.as_ref() == Some(&stamp) {
        return Ok(old.clone());
    }
    let values = parse_report(BufReader::new(&file))?;
    if stamp != FileStamp::from(&std::fs::metadata(path)?) {
        return Err(
            io::Error::new(io::ErrorKind::Interrupted, "report changed during read").into(),
        );
    }
    Ok(Arc::new(Report {
        values,
        modified: Some(before.modified()?),
        stamp: Some(stamp),
        error: None,
    }))
}

#[derive(Default)]
struct Reports {
    state: Arc<Report>,
    metrics: Arc<Report>,
    pid: Option<u64>,
    history: History,
    restart: bool,
}

impl Reports {
    fn observe(&mut self, state: Arc<Report>, metrics: Arc<Report>) -> Option<(Rec, RecTs)> {
        let state_changed = !Arc::ptr_eq(&state, &self.state) && self.state != state;
        let restarted = self
            .pid
            .zip(state.values.daemon_pid)
            .is_some_and(|(a, b)| a != b);
        self.pid = state.values.daemon_pid.or(self.pid);
        self.restart |= restarted;
        // Combined reports contain cache effectiveness in state. With
        // split reports, never use state counters as a substitute for hits.
        let combined = state.values.has_cache_counters();
        let old_combined = self.state.values.has_cache_counters();
        let metrics_changed = if combined {
            state_changed
        } else {
            old_combined || (!Arc::ptr_eq(&metrics, &self.metrics) && self.metrics != metrics)
        };
        if !state_changed && !metrics_changed {
            return None;
        }
        let now = SystemTime::now();
        let mut rec = state.values.clone();
        rec.state_timestamp = state.modified;
        let mut errors = Vec::new();
        errors.extend(state.error.clone());
        if combined {
            rec.metrics_timestamp = state.modified;
        } else if self.restart && !metrics_changed {
            errors.push("Waiting for metrics from the new daemon".to_string());
        } else {
            rec = rec.with_metrics(&metrics.values);
            rec.metrics_timestamp = metrics.modified;
            errors.extend(metrics.error.clone());
        }
        rec.error = (!errors.is_empty()).then(|| errors.join("\n"));
        if metrics_changed && rec.metrics_timestamp.is_some() {
            let previous = if old_combined {
                &self.state
            } else {
                &self.metrics
            };
            rec.reset = self.restart || starts_window(&previous.values, &rec);
            self.restart = false;
        }
        // Keep only chart inputs in the history. Worker tables belong
        // to the current report and can be large on many-core systems.
        let workers = std::mem::take(&mut rec.workers);
        if state_changed {
            let mut gauges = rec.clone();
            gauges.allowed_accesses = state.values.allowed_accesses;
            gauges.denied_accesses = state.values.denied_accesses;
            self.history.state.insert(now, gauges);
        }
        if metrics_changed || restarted {
            self.history.metrics.insert(now, rec.clone());
        }
        rec.workers = workers;
        self.history.state.prune(now, TTL);
        self.history.metrics.prune(now, TTL);
        self.state = state;
        self.metrics = metrics;
        Some((rec, self.history.ts()))
    }
}

fn state_file(path: &str) -> &str {
    // 1.3 through 1.3.2 placed the file directly under /run.
    if matches!(
        path,
        "/run/fapolicyd/fapolicyd.state" | "/var/run/fapolicyd/fapolicyd.state"
    ) && matches!(Path::new(path).try_exists(), Ok(false))
        && Path::new("/run/fapolicyd.state").exists()
    {
        "/run/fapolicyd.state"
    } else {
        path
    }
}

pub fn read(path: &str, kill: Arc<AtomicBool>) -> Result<Receiver<(Rec, RecTs)>, Error> {
    read_reports(path, None, kill)
}

/// Watch directories rather than inodes. The bounded timeout also covers
/// directories which did not yet exist when the observer was started.
pub fn read_reports(
    path: &str,
    metrics_path: Option<&str>,
    kill: Arc<AtomicBool>,
) -> Result<Receiver<(Rec, RecTs)>, Error> {
    let (tx, rx) = mpsc::sync_channel(1);
    let path = path.to_owned();
    let metrics_path = metrics_path.map(str::to_owned);
    thread::Builder::new()
        .name("fapolicyd-reports".into())
        .spawn(move || {
            let (wake, events) = mpsc::sync_channel(1);
            let targets = [Some(path.clone()), metrics_path.clone()];
            let signal = wake.clone();
            let mut watcher =
                notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
                    if let Ok(ev) = ev {
                        if matches!(
                            ev.kind,
                            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                        ) && ev
                            .paths
                            .iter()
                            .any(|p| targets.iter().flatten().any(|t| p == Path::new(t)))
                        {
                            let _ = signal.try_send(());
                        }
                    }
                })
                .ok();
            if let Some(w) = &mut watcher {
                for target in std::iter::once(&path).chain(metrics_path.iter()) {
                    if let Some(dir) = Path::new(target).parent() {
                        let _ = w.watch(dir, RecursiveMode::NonRecursive);
                    }
                }
            }

            let mut reports = Reports::default();
            while !kill.load(Ordering::Acquire) {
                let state = load(state_file(&path), &reports.state);
                let metrics = metrics_path
                    .as_deref()
                    .map(|p| load(p, &reports.metrics))
                    .unwrap_or_default();
                if let Some(sample) = reports.observe(state, metrics) {
                    let mut pending = sample;
                    loop {
                        if kill.load(Ordering::Acquire) {
                            return;
                        }
                        match tx.try_send(pending) {
                            Ok(()) => break,
                            Err(mpsc::TrySendError::Disconnected(_)) => return,
                            Err(mpsc::TrySendError::Full(sample)) => pending = sample,
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
                // Coalesce a truncate followed by several writes. Do not wait
                // indefinitely if the daemon stops writing or replaces its path.
                if events.recv_timeout(POLL).is_ok() {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        })?;
    Ok(rx)
}
