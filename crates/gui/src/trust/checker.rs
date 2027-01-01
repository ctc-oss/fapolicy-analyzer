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

//! Background trust checks, replacing `check.rs` in fapolicy-pyo3 and the
//! `request_system_trust` / `request_ancillary_trust` epics.
//!
//! Hashing runs on rayon's pool. Batches come back over a bounded channel and are
//! coalesced into at most a few store updates per second, so a 300k-entry system
//! trust database does not flood the UI.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fapolicy_trust::db::Rec;
use gtk::glib;
use rayon::prelude::*;
use std::path::Path;

use super::{TrustEntry, TrustKind};
use crate::i18n::tr;
use crate::store::{Action, NotificationKind, Store, Subscription, SystemState, TrustAction};

/// Entries hashed per work item.
const BATCH_SIZE: usize = 500;
/// Batches buffered between the workers and the main loop.
const CHANNEL_CAPACITY: usize = 256;
/// Minimum time between store updates while a check runs.
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);

enum Message {
    Checked(Vec<TrustEntry>),
    Done,
}

struct Inner {
    store: Store,
    next_generation: Cell<u64>,
    /// Cancellation flag of the running check per database.
    running: RefCell<HashMap<TrustKind, Arc<AtomicBool>>>,
    watches: RefCell<Vec<Subscription>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        for cancelled in self.running.get_mut().values() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}

/// Starts and cancels trust checks, publishing results to the store. Cheap to clone.
#[derive(Clone)]
pub struct TrustChecker(Rc<Inner>);

impl TrustChecker {
    /// Create the checker. It re-checks the ancillary trust whenever the system
    /// state changes (changesets applied, session restored, deployed).
    pub fn new(store: &Store) -> TrustChecker {
        let checker = TrustChecker(Rc::new(Inner {
            store: store.clone(),
            next_generation: Cell::new(1),
            running: RefCell::default(),
            watches: RefCell::default(),
        }));

        // Published trust changes only with the checkpoint. Ordinary draft
        // edits must not cancel a long-running check of the active database.
        for kind in [TrustKind::System, TrustKind::Ancillary] {
            let weak = Rc::downgrade(&checker.0);
            let first = Cell::new(true);
            let watch = store.select(
                move |state| {
                    match kind {
                        TrustKind::System => &state.checkpoint,
                        TrustKind::Ancillary => &state.system,
                    }
                    .as_ref()
                    .map(Arc::as_ptr)
                },
                move |_| {
                    if !first.replace(false) {
                        if let Some(inner) = weak.upgrade() {
                            TrustChecker(inner).check(kind);
                        }
                    }
                },
            );
            checker.0.watches.borrow_mut().push(watch);
        }
        checker
    }

    pub fn check_all(&self) {
        self.check(TrustKind::System);
        self.check(TrustKind::Ancillary);
    }

    /// Start checking one database, cancelling a check of it already running.
    pub fn check(&self, kind: TrustKind) {
        let inner = &self.0;
        let generation = inner.next_generation.get();
        inner.next_generation.set(generation + 1);

        let cancelled = Arc::new(AtomicBool::new(false));
        if let Some(previous) = inner
            .running
            .borrow_mut()
            .insert(kind, Arc::clone(&cancelled))
        {
            previous.store(true, Ordering::Relaxed);
        }

        let snapshot = match kind {
            TrustKind::System => inner.store.state().checkpoint.clone(),
            TrustKind::Ancillary => inner.store.state().system.clone(),
        };
        let total = snapshot.as_ref().map_or(0, |system| match kind {
            TrustKind::System => system.trust_db.active().len(),
            TrustKind::Ancillary => system
                .trust_db
                .editable()
                .filter(|(_, rec)| rec.is_ancillary())
                .count(),
        });
        log::debug!("checking {total} {kind:?} trust entries (run {generation})");
        inner.store.dispatch(Action::Trust(TrustAction::Started {
            kind,
            generation,
            total,
        }));

        let (tx, rx) = async_channel::bounded(CHANNEL_CAPACITY);
        spawn_workers(snapshot, kind, tx, Arc::clone(&cancelled));

        let store = inner.store.clone();
        let started = Instant::now();
        glib::spawn_future_local(async move {
            let outcome = receive(&rx, &store, kind, generation, &cancelled).await;
            // dropping rx makes any blocked worker's send fail, so they stop
            drop(rx);
            match outcome {
                Outcome::Finished => {
                    log::info!(
                        "{kind:?} trust check {generation} finished in {:.1?}",
                        started.elapsed()
                    );
                    store.dispatch(Action::Trust(TrustAction::Finished { kind, generation }))
                }
                Outcome::Cancelled => log::debug!("{kind:?} trust check {generation} cancelled"),
                Outcome::WorkerDied => {
                    let error = load_error(kind);
                    log::error!("{error}: worker stopped before finishing");
                    store.dispatch(Action::Trust(TrustAction::Failed {
                        kind,
                        generation,
                        error: error.clone(),
                    }));
                    store.notify_user(error, NotificationKind::Error);
                }
            }
        });
    }
}

enum Outcome {
    Finished,
    Cancelled,
    WorkerDied,
}

fn spawn_workers(
    snapshot: Option<Arc<SystemState>>,
    kind: TrustKind,
    tx: async_channel::Sender<Message>,
    cancelled: Arc<AtomicBool>,
) {
    // A plain thread drives rayon so the main loop never blocks on the pool.
    thread::spawn(move || {
        if let Some(system) = snapshot {
            let trust: Vec<&Rec> = match kind {
                TrustKind::System => system.trust_db.active().iter().collect(),
                TrustKind::Ancillary => system
                    .trust_db
                    .editable()
                    .filter_map(|(_, rec)| rec.is_ancillary().then_some(rec))
                    .collect(),
            };
            let directory = Path::new(&system.config.system.trust_dir_path);
            trust
                .par_chunks(BATCH_SIZE)
                .try_for_each_with(tx.clone(), |tx, chunk| {
                    if cancelled.load(Ordering::Relaxed) {
                        return Err(());
                    }
                    let entries = chunk
                        .iter()
                        .map(|rec| TrustEntry::checked(rec, directory))
                        .collect();
                    tx.send_blocking(Message::Checked(entries)).map_err(|_| ())
                })
                .ok();
        }
        // Ignore a closed channel: the receiver went away because it was cancelled.
        let _ = tx.send_blocking(Message::Done);
    });
}

async fn receive(
    rx: &async_channel::Receiver<Message>,
    store: &Store,
    kind: TrustKind,
    generation: u64,
    cancelled: &AtomicBool,
) -> Outcome {
    loop {
        let Ok(first) = rx.recv().await else {
            return if cancelled.load(Ordering::Relaxed) {
                Outcome::Cancelled
            } else {
                Outcome::WorkerDied
            };
        };
        if cancelled.load(Ordering::Relaxed) {
            return Outcome::Cancelled;
        }

        // Take whatever else is already waiting, then publish it in one update.
        let mut entries = Vec::new();
        let mut done = false;
        for message in std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            match message {
                Message::Checked(batch) => entries.extend(batch),
                Message::Done => done = true,
            }
        }
        if !entries.is_empty() {
            store.dispatch(Action::Trust(TrustAction::Checked {
                kind,
                generation,
                entries,
            }));
        }
        if done {
            return Outcome::Finished;
        }
        glib::timeout_future(FLUSH_INTERVAL).await;
    }
}

fn load_error(kind: TrustKind) -> String {
    match kind {
        TrustKind::System => tr("Error loading System Trust"),
        TrustKind::Ancillary => tr("Error loading Ancillary Trust"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::TrustStatus;
    use fapolicy_trust::{source::TrustSource, Trust};

    fn batches(snapshot: &Arc<SystemState>, kind: TrustKind) -> Vec<TrustEntry> {
        let (tx, rx) = async_channel::bounded(1);
        spawn_workers(
            Some(snapshot.clone()),
            kind,
            tx,
            Arc::new(AtomicBool::new(false)),
        );
        let mut entries = Vec::new();
        while let Message::Checked(chunk) = rx.recv_blocking().expect("worker completion") {
            assert!(chunk.len() <= BATCH_SIZE);
            entries.extend(chunk);
        }
        entries
    }

    #[test]
    fn worker_keeps_each_editable_source_separate_from_publication() {
        let dir = tempfile::tempdir().expect("directory");
        let path = dir.path().join("absent");
        let filename = path.to_str().expect("UTF-8");
        let mut system = SystemState::empty(&Default::default());
        system.config.system.trust_dir_path = dir.path().display().to_string();
        for index in 0..=BATCH_SIZE {
            let name = dir.path().join(format!("site-{index}.trust"));
            system.trust_db.put_source(Rec::from_source(
                Trust::new(filename, 0, "invalid"),
                TrustSource::DFile(name.display().to_string()),
            ));
        }
        system.trust_db.put_source(Rec::from_source(
            Trust::new(filename, 0, &"0".repeat(64)),
            TrustSource::Ancillary,
        ));
        let snapshot = Arc::new(system);
        assert!(batches(&snapshot, TrustKind::System).is_empty());
        let entries = batches(&snapshot, TrustKind::Ancillary);
        assert_eq!(entries.len(), BATCH_SIZE + 2);
        let unique: std::collections::BTreeSet<_> = entries
            .iter()
            .map(|entry| entry.destination.as_deref())
            .collect();
        assert_eq!(unique.len(), entries.len());
        assert!(unique.contains(&Some("site-0.trust")));
        for entry in entries {
            assert_eq!(entry.path(), filename);
            if entry.destination.as_deref() == Some("") {
                assert_eq!(entry.status, TrustStatus::Missing);
            } else {
                assert_eq!(entry.status, TrustStatus::Unknown);
                assert!(entry.record.diagnostic().is_some());
            }
        }
    }
}
