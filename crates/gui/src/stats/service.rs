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

//! Start one report stream the first time Cache Stats opens. The application
//! owns it across page changes and signals cancellation on shutdown.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::Duration;

use fapolicy_daemon::stats::read_reports;
use gtk::glib;

use crate::store::{Action, StatsAction, Store};

struct Inner {
    store: Store,
    path: PathBuf,
    started: Cell<bool>,
    stop: Arc<AtomicBool>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
pub struct StatsService(Rc<Inner>);

impl StatsService {
    pub fn new(store: &Store, path: impl Into<PathBuf>) -> StatsService {
        StatsService(Rc::new(Inner {
            store: store.clone(),
            path: path.into(),
            started: Cell::new(false),
            stop: Arc::default(),
        }))
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    pub fn start(&self) {
        let inner = &self.0;
        if inner.stop.load(Ordering::Acquire) || inner.started.replace(true) {
            return;
        }
        let metrics = inner.path.with_extension("metrics");
        let reports = match read_reports(
            &inner.path.to_string_lossy(),
            Some(&metrics.to_string_lossy()),
            inner.stop.clone(),
        ) {
            Ok(rx) => rx,
            Err(e) => {
                inner.started.set(false);
                inner
                    .store
                    .dispatch(Action::Stats(StatsAction::Failed(e.to_string())));
                return;
            }
        };

        log::debug!("Cache Stats stream started");
        inner.store.dispatch(Action::Stats(StatsAction::Started));
        // read_reports does all file IO on its own worker. Its bounded channel
        // carries a full history snapshot. Consume at most five per second.
        let owner = Rc::downgrade(inner);
        glib::spawn_future_local(async move {
            while let Some(inner) = owner.upgrade() {
                if inner.stop.load(Ordering::Acquire) {
                    break;
                }
                match reports.try_recv() {
                    Ok(sample) => {
                        log::debug!(
                            "Cache Stats update: {} state samples, {} metrics samples, reset={}, error={}",
                            sample.1.state_timestamps.len(),
                            sample.1.timestamps.len(),
                            sample.0.reset,
                            sample.0.error.is_some(),
                        );
                        inner
                            .store
                            .dispatch(Action::Stats(StatsAction::Sample(Rc::new(sample))));
                    }
                    Err(TryRecvError::Empty) => {}
                    Err(e @ TryRecvError::Disconnected) => {
                        inner.started.set(false);
                        inner
                            .store
                            .dispatch(Action::Stats(StatsAction::Failed(e.to_string())));
                        break;
                    }
                }
                drop(inner);
                glib::timeout_future(Duration::from_millis(200)).await;
            }
        });
    }

    /// Terminal for this service. Ignore even a queued sample after shutdown.
    pub fn shutdown(&self) {
        if !self.0.stop.swap(true, Ordering::AcqRel) && self.0.started.replace(false) {
            log::debug!("Cache Stats stream cancellation requested");
            self.0.store.dispatch(Action::Stats(StatsAction::Stopped));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_daemon::stats::{Rec, RecTs};
    use std::fs;
    use std::time::{Instant, SystemTime};

    fn replace(path: &Path, report: &str, mtime: u64) {
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, report).unwrap();
        fs::File::open(&tmp)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(mtime))
            .unwrap();
        fs::rename(tmp, path).unwrap();
    }

    async fn sample(store: &Store, n: u64) -> Rc<(Rec, RecTs)> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while store.state().stats.samples < n {
            assert!(
                Instant::now() < deadline,
                "Missing sample {n}, {:?}",
                store.state().stats
            );
            glib::timeout_future(Duration::from_millis(20)).await;
        }
        assert_eq!(store.state().stats.samples, n);
        store.state().stats.history.clone().unwrap()
    }

    #[test]
    fn reports_missing_then_samples() {
        glib::MainContext::new().block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("fapolicyd.state");
            let store = Store::new();
            let service = StatsService::new(&store, &path);
            service.start();
            assert!(sample(&store, 1).await.0.error.is_some());

            service.clone().start();
            replace(&path, "q_size: 640\nObject hits: 12\n", 100);
            let report = sample(&store, 2).await;
            assert_eq!(report.0.error, None);
            assert_eq!(report.0.q_size, Some(640));
            assert_eq!(report.0.object_hits, Some(12));
            assert_eq!(report.1.timestamps, report.1.state_timestamps);

            service.shutdown();
            service.start();
            replace(&path, "Object hits: 20\n", 200);
            glib::timeout_future(Duration::from_millis(400)).await;
            assert!(!store.state().stats.running);
            assert_eq!(store.state().stats.samples, 2);
        });
    }

    #[test]
    fn split_reports_replacement_resets_recovery_and_legacy_precedence() {
        glib::MainContext::new().block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let state = dir.path().join("fapolicyd.state");
            let metrics = dir.path().join("fapolicyd.metrics");
            let store = Store::new();
            let service = StatsService::new(&store, &state);
            replace(
                &state,
                "decision_threads: 2\nPer worker Object cache size: 100\nObject slots in use: 12\n",
                100,
            );
            replace(
                &metrics,
                "Object hits: 3000000000\nDecision worker 0 Object hits: 2\n",
                200,
            );
            service.start();
            let first = sample(&store, 1).await;
            assert_eq!(first.1.object_cache_size, [Some(200)]);
            assert_eq!(first.1.object_hits, [Some(3_000_000_000)]);
            assert_eq!(first.1.state_timestamps, [100.0]);
            assert_eq!(first.1.timestamps, [200.0]);

            replace(&metrics, "Object hits: 0\n", 300);
            let reset = sample(&store, 2).await;
            assert_eq!(reset.1.object_hits, [Some(3_000_000_000), Some(0)]);
            assert_eq!(reset.1.resets, [false, true]);
            assert_eq!(reset.1.state_timestamps, [100.0]);

            fs::remove_file(&metrics).unwrap();
            let missing = sample(&store, 3).await;
            assert!(missing
                .0
                .error
                .as_ref()
                .unwrap()
                .contains("fapolicyd.metrics"));
            assert_eq!(missing.0.object_hits, None);
            assert_eq!(missing.1.object_hits.last(), Some(&None));
            assert_eq!(missing.1.object_slots_in_use, [Some(12)]);

            replace(&metrics, "Object hits: 99\n", 400);
            let recovered = sample(&store, 4).await;
            assert_eq!(recovered.0.error, None);
            assert_eq!(recovered.0.object_hits, Some(99));

            replace(&state, "Object hits: 4\nObject slots in use: 6\n", 500);
            let legacy = sample(&store, 5).await;
            assert_eq!(legacy.0.object_hits, Some(4));
            assert_eq!(legacy.1.state_timestamps, [100.0, 500.0]);
            assert_eq!(legacy.1.timestamps.last(), Some(&500.0));
            assert_eq!(legacy.1.object_slots_in_use, [Some(12), Some(6)]);
            service.shutdown();
        });
    }
}
