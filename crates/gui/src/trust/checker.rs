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
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fapolicy_trust::db::Rec;
use gtk::glib;
use rayon::prelude::*;

use super::{TrustEntry, TrustKind, TrustStatus};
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

struct Run {
    generation: u64,
    cancelled: Arc<AtomicBool>,
    // Never keep the channel open if its main-loop task goes away.
    receiver: async_channel::WeakReceiver<Message>,
}

impl Run {
    fn cancel(self, kind: TrustKind, reason: &str) {
        self.cancelled.store(true, Ordering::Release);
        // A full queue can leave every Rayon thread blocked in send_blocking.
        // Wake them immediately, even if GTK will never poll receive() again.
        if let Some(rx) = self.receiver.upgrade() {
            rx.close();
        }
        log::debug!(
            "{kind:?} trust worker {} cancellation requested ({reason})",
            self.generation
        );
    }
}

struct Inner {
    store: Store,
    next_generation: Cell<u64>,
    stopped: Cell<bool>,
    running: RefCell<HashMap<TrustKind, Run>>,
    watches: RefCell<Vec<Subscription>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        for (kind, run) in self.running.get_mut().drain() {
            run.cancel(kind, "drop");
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
            stopped: Cell::new(false),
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

    /// Terminal for this checker. An in-progress file read may still finish.
    /// Never wait for a filesystem operation on the GTK thread.
    pub fn shutdown(&self) {
        if self.0.stopped.replace(true) {
            return;
        }
        self.0.watches.borrow_mut().clear();
        let runs = self.0.running.take();
        log::debug!("Trust checker shutdown requested: active={}", runs.len());
        for (kind, run) in runs {
            run.cancel(kind, "shutdown");
        }
    }

    /// Start checking one database, cancelling a check of it already running.
    pub fn check(&self, kind: TrustKind) {
        let inner = &self.0;
        if inner.stopped.get() {
            return;
        }
        let generation = inner.next_generation.get();
        inner.next_generation.set(generation + 1);

        let (tx, rx) = async_channel::bounded(CHANNEL_CAPACITY);
        let cancelled = Arc::new(AtomicBool::new(false));
        let run = Run {
            generation,
            cancelled: Arc::clone(&cancelled),
            receiver: rx.downgrade(),
        };
        if let Some(previous) = inner.running.borrow_mut().insert(kind, run) {
            previous.cancel(kind, "refresh");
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

        spawn_workers(snapshot, kind, generation, tx, Arc::clone(&cancelled));

        let owner = Rc::downgrade(inner);
        let store = inner.store.clone();
        let started = Instant::now();
        glib::spawn_future_local(async move {
            let outcome = receive(&rx, &store, kind, generation, &cancelled).await;
            drop(rx);
            if let Some(inner) = owner.upgrade() {
                // A stale receiver must never remove its replacement.
                inner
                    .running
                    .borrow_mut()
                    .retain(|_, run| run.generation != generation);
            }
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

#[derive(Default)]
struct StatusCounts {
    trusted: usize,
    discrepancy: usize,
    missing: usize,
    error: usize,
    unknown: usize,
}

impl StatusCounts {
    fn observe(&mut self, status: TrustStatus) {
        match status {
            TrustStatus::Trusted => self.trusted += 1,
            TrustStatus::Discrepancy => self.discrepancy += 1,
            TrustStatus::Missing => self.missing += 1,
            TrustStatus::Error => self.error += 1,
            TrustStatus::Unknown => self.unknown += 1,
        }
    }
}

fn check_batch(
    chunk: &[&Rec],
    directory: &Path,
    mut stopped: impl FnMut() -> bool,
) -> Result<Vec<TrustEntry>, ()> {
    let mut entries = Vec::with_capacity(chunk.len());
    for record in chunk {
        if stopped() {
            return Err(());
        }
        entries.push(TrustEntry::checked(record, directory));
    }
    Ok(entries)
}

fn spawn_workers(
    snapshot: Option<Arc<SystemState>>,
    kind: TrustKind,
    generation: u64,
    tx: async_channel::Sender<Message>,
    cancelled: Arc<AtomicBool>,
) {
    // A plain thread drives rayon so the main loop never blocks on the pool.
    let worker = thread::Builder::new().spawn(move || {
        let started = Instant::now();
        let entries = AtomicUsize::new(0);
        let batches = AtomicUsize::new(0);
        let stopped = || cancelled.load(Ordering::Acquire) || tx.is_closed();
        if let Some(system) = snapshot {
            let trust: Vec<&Rec> = match kind {
                TrustKind::System => system
                    .trust_db
                    .active()
                    .iter()
                    .take_while(|_| !stopped())
                    .collect(),
                TrustKind::Ancillary => system
                    .trust_db
                    .editable()
                    .take_while(|_| !stopped())
                    .filter_map(|(_, rec)| rec.is_ancillary().then_some(rec))
                    .collect(),
            };
            let directory = Path::new(&system.config.system.trust_dir_path);
            let _ = trust.par_chunks(BATCH_SIZE).try_for_each(|chunk| {
                let batch = check_batch(chunk, directory, stopped)?;
                tx.send_blocking(Message::Checked(batch)).map_err(|_| ())?;
                entries.fetch_add(chunk.len(), Ordering::Relaxed);
                batches.fetch_add(1, Ordering::Relaxed);
                Ok::<_, ()>(())
            });
        }
        // Includes channel backpressure through the last delivered batch,
        // before waiting for the UI's final coalescing interval.
        let status = if cancelled.load(Ordering::Acquire) {
            "cancelled"
        } else if tx.is_closed() {
            "disconnected"
        } else {
            "completed"
        };
        log::debug!(
            "{kind:?} trust worker {generation} {status}: entries={} batches={} elapsed_us={}",
            entries.into_inner(),
            batches.into_inner(),
            started.elapsed().as_micros()
        );
        if !stopped() {
            let _ = tx.send_blocking(Message::Done);
        }
    });
    // A failed spawn drops the sender. receive() then reports WorkerDied.
    if let Err(error) = worker {
        log::error!("{kind:?} trust worker {generation} failed to start: {error}");
    }
}

async fn receive(
    rx: &async_channel::Receiver<Message>,
    store: &Store,
    kind: TrustKind,
    generation: u64,
    cancelled: &AtomicBool,
) -> Outcome {
    let mut counts = StatusCounts::default();
    loop {
        let Ok(first) = rx.recv().await else {
            return if cancelled.load(Ordering::Acquire) {
                Outcome::Cancelled
            } else {
                Outcome::WorkerDied
            };
        };
        if cancelled.load(Ordering::Acquire) {
            return Outcome::Cancelled;
        }

        // Take whatever else is already waiting, then publish it in one update.
        let mut entries = Vec::new();
        let mut done = false;
        for message in std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            match message {
                Message::Checked(batch) => entries.extend(
                    batch
                        .into_iter()
                        .inspect(|entry| counts.observe(entry.status)),
                ),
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
        // A subscriber may have requested a new run during dispatch.
        if cancelled.load(Ordering::Acquire) {
            return Outcome::Cancelled;
        }
        if done {
            log::debug!(
                "{kind:?} trust statuses {generation}: trusted={} discrepancy={} missing={} error={} unknown={}",
                counts.trusted,
                counts.discrepancy,
                counts.missing,
                counts.error,
                counts.unknown,
            );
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
    use fapolicy_trust::{source::TrustSource, Trust};

    #[test]
    fn cancellation_between_files_discards_the_partial_batch() {
        let record = Rec::without_source(Trust::new("/unused", 0, "invalid"));
        let mut polls = 0;
        let result = check_batch(&[&record; BATCH_SIZE], Path::new("/"), || {
            polls += 1;
            polls == 3
        });
        assert!(result.is_err());
        assert_eq!(polls, 3);
    }

    fn install_run(
        checker: &TrustChecker,
        rx: &async_channel::Receiver<Message>,
    ) -> Arc<AtomicBool> {
        let cancelled = Arc::new(AtomicBool::new(false));
        checker.0.running.borrow_mut().insert(
            TrustKind::System,
            Run {
                generation: 1,
                cancelled: Arc::clone(&cancelled),
                receiver: rx.downgrade(),
            },
        );
        cancelled
    }

    #[test]
    fn shutdown_wakes_a_full_channel_and_ignores_queued_completion() {
        let store = Store::new();
        let checker = TrustChecker::new(&store);
        let (tx, rx) = async_channel::bounded(1);
        let cancelled = install_run(&checker, &rx);
        tx.try_send(Message::Done).expect("fill queue");
        let (exited, result) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let closed = tx.send_blocking(Message::Done).is_err();
            exited.send(closed).expect("send result");
        });
        checker.shutdown();
        assert!(result
            .recv_timeout(Duration::from_secs(5))
            .expect("sender woke"));
        worker.join().expect("sender finished");
        let outcome = glib::MainContext::new().block_on(receive(
            &rx,
            &store,
            TrustKind::System,
            1,
            &cancelled,
        ));
        assert!(matches!(outcome, Outcome::Cancelled));
        checker.shutdown();
        checker.check_all();
        assert!(checker.0.running.borrow().is_empty());
        assert_eq!(checker.0.next_generation.get(), 1);
    }

    #[test]
    fn last_owner_cancels_without_masking_worker_failure() {
        let store = Store::new();
        let checker = TrustChecker::new(&store);
        let (tx, rx) = async_channel::bounded(1);
        let cancelled = install_run(&checker, &rx);
        drop(tx);
        let outcome = glib::MainContext::new().block_on(receive(
            &rx,
            &store,
            TrustKind::System,
            1,
            &cancelled,
        ));
        assert!(matches!(outcome, Outcome::WorkerDied));
        let (tx, rx) = async_channel::bounded(1);
        let cancelled = install_run(&checker, &rx);
        let other = checker.clone();
        drop(checker);
        assert!(!tx.is_closed());
        drop(other);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(tx.is_closed());
    }

    fn batches(snapshot: &Arc<SystemState>, kind: TrustKind) -> Vec<TrustEntry> {
        let (tx, rx) = async_channel::bounded(1);
        spawn_workers(
            Some(snapshot.clone()),
            kind,
            1,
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
