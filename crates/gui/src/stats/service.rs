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

//! Watches fapolicyd's state file on a worker thread and feeds the store,
//! replacing `stats::read` as used by `start_stat_stream`. Started the first time
//! the stats page opens and kept running (with its history) until exit, as the
//! Python stream was.
//!
//! The file is polled once a second by modification time instead of through
//! inotify: it also works when the file appears later (the Python watcher panicked
//! if it was missing), and the worker can always see its stop flag.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fapolicy_daemon::stats::{parse, Rec};
use gtk::glib;

use crate::store::{Action, StatsAction, Store};

const POLL: Duration = Duration::from_secs(1);

enum Message {
    Sample(i64, Box<Rec>),
    Unreadable(String),
}

struct Inner {
    store: Store,
    path: PathBuf,
    started: Cell<bool>,
    stop: Arc<AtomicBool>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Cheap to clone.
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

    /// Start watching (once).
    pub fn start(&self) {
        let inner = &self.0;
        if inner.started.replace(true) {
            return;
        }
        let (tx, rx) = async_channel::unbounded();
        let path = inner.path.clone();
        let stop = Arc::clone(&inner.stop);
        let spawned = thread::Builder::new()
            .name("stats".into())
            .spawn(move || watch(&path, &stop, &tx));
        if let Err(e) = spawned {
            log::error!("failed to start the stats watcher: {e}");
            inner.started.set(false);
            return;
        }
        inner.store.dispatch(Action::Stats(StatsAction::Started));

        let store = inner.store.clone();
        glib::spawn_future_local(async move {
            while let Ok(message) = rx.recv().await {
                store.dispatch(Action::Stats(match message {
                    Message::Sample(at, rec) => StatsAction::Sample { at, rec },
                    Message::Unreadable(problem) => StatsAction::Unreadable(problem),
                }));
            }
        });
    }

    /// Stop the watcher (application exit).
    pub fn shutdown(&self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// Read the file whenever its modification time changes; report problems once
/// until they change.
fn watch(path: &Path, stop: &AtomicBool, tx: &async_channel::Sender<Message>) {
    let mut last_modified = None;
    let mut last_problem: Option<String> = None;
    while !stop.load(Ordering::Relaxed) {
        let result = path
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|e| format!("{}: {e}", path.display()));
        let message = match result {
            Ok(modified) if Some(modified) == last_modified => None,
            Ok(modified) => match parse(&path.to_string_lossy()) {
                Ok(rec) => {
                    last_modified = Some(modified);
                    last_problem = None;
                    Some(Message::Sample(now(), Box::new(rec)))
                }
                // fapolicyd may be mid-write; try again next round
                Err(e) => Some(Message::Unreadable(format!("{}: {e}", path.display()))),
            },
            Err(problem) => Some(Message::Unreadable(problem)),
        };
        match message {
            Some(Message::Unreadable(problem)) if last_problem.as_ref() == Some(&problem) => {}
            Some(message) => {
                if let Message::Unreadable(problem) = &message {
                    last_problem = Some(problem.clone());
                }
                if tx.send_blocking(message).is_err() {
                    return;
                }
            }
            None => {}
        }
        thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_missing_then_samples() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fapolicyd.state");
        let (tx, rx) = async_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (path, stop) = (path.clone(), Arc::clone(&stop));
            thread::spawn(move || watch(&path, &stop, &tx))
        };
        assert!(matches!(rx.recv_blocking(), Ok(Message::Unreadable(_))));
        std::fs::write(&path, "q_size: 640\nObject hits: 12\n").expect("write");
        match rx.recv_blocking() {
            Ok(Message::Sample(_, rec)) => {
                assert_eq!(rec.q_size, 640);
                assert_eq!(rec.object_hits, 12);
            }
            _ => panic!("expected a sample"),
        }
        stop.store(true, Ordering::Relaxed);
        worker.join().expect("join");
    }
}
