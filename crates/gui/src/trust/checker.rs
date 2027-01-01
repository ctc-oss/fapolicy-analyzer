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

use fapolicy_trust::Trust;
use gtk::glib;
use rayon::prelude::*;

use super::{check, TrustEntry, TrustKind};
use crate::i18n::tr;
use crate::store::{Action, NotificationKind, Store, Subscription, TrustAction};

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
    system_watch: RefCell<Option<Subscription>>,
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
            system_watch: RefCell::default(),
        }));

        let weak = Rc::downgrade(&checker.0);
        let first = Cell::new(true);
        let watch = store.select(
            |state| state.system.as_ref().map(|s| Arc::as_ptr(s) as usize),
            move |_| {
                if first.replace(false) {
                    return;
                }
                if let Some(inner) = weak.upgrade() {
                    TrustChecker(inner).check(TrustKind::Ancillary);
                }
            },
        );
        checker.0.system_watch.replace(Some(watch));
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

        let trust = self.collect(kind);
        log::debug!(
            "checking {} {kind:?} trust entries (run {generation})",
            trust.len()
        );
        inner.store.dispatch(Action::Trust(TrustAction::Started {
            kind,
            generation,
            total: trust.len(),
        }));

        let (tx, rx) = async_channel::bounded(CHANNEL_CAPACITY);
        spawn_workers(trust, tx, Arc::clone(&cancelled));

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

    /// Trust records of one kind from the current system state.
    fn collect(&self, kind: TrustKind) -> Vec<Trust> {
        let state = self.0.store.state();
        let Some(system) = state.system.as_ref() else {
            return Vec::new();
        };
        system
            .trust_db
            .values()
            .into_iter()
            .filter(|rec| match kind {
                TrustKind::System => rec.is_system(),
                TrustKind::Ancillary => rec.is_ancillary(),
            })
            .map(|rec| rec.trusted.clone())
            .collect()
    }
}

enum Outcome {
    Finished,
    Cancelled,
    WorkerDied,
}

fn spawn_workers(
    trust: Vec<Trust>,
    tx: async_channel::Sender<Message>,
    cancelled: Arc<AtomicBool>,
) {
    // A plain thread drives rayon so the main loop never blocks on the pool.
    thread::spawn(move || {
        trust
            .par_chunks(BATCH_SIZE)
            .try_for_each_with(tx.clone(), |tx, chunk| {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(());
                }
                let entries = chunk.iter().map(check).collect();
                tx.send_blocking(Message::Checked(entries)).map_err(|_| ())
            })
            .ok();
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
            return Outcome::WorkerDied;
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
