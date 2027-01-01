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

//! Profiling: run a target under a profiling fapolicyd instance and collect its
//! events, replacing `profiler_feature.py` and the `Profiler` binding. The
//! service is owned by the application, so a run survives page changes.

pub mod args;
pub mod output;
pub mod run;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use gtk::glib;

use crate::i18n::tr;
use crate::privilege;
use crate::store::profiler::RunStart;
use crate::store::{Action, NotificationKind, ProfilerAction, Store};
use args::{validate, Context, ProfilerForm};
use run::{RunEvent, RunHandle};

/// How long shutdown waits for a run to put fapolicyd back.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(30);

struct Inner {
    store: Store,
    handle: RefCell<Option<RunHandle>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.get_mut() {
            handle.kill();
        }
    }
}

/// Starts and stops profiling runs, publishing their progress to the store.
/// Cheap to clone.
#[derive(Clone)]
pub struct ProfilerService(Rc<Inner>);

impl ProfilerService {
    pub fn new(store: &Store) -> ProfilerService {
        ProfilerService(Rc::new(Inner {
            store: store.clone(),
            handle: RefCell::default(),
        }))
    }

    pub fn is_running(&self) -> bool {
        self.0.handle.borrow().is_some()
    }

    /// Validate the form and start a run (Start button). Invalid arguments are
    /// reported as one notification, as the Python page did.
    pub fn start(&self, form: &ProfilerForm) {
        let store = &self.0.store;
        if self.is_running() {
            return;
        }
        let Some(system) = store.state().system.clone() else {
            return;
        };
        let gui_path = std::env::var("PATH").unwrap_or_default();
        let ctx = Context {
            users: &system.users,
            current_uid: privilege::effective_uid().unwrap_or(0),
            path: &gui_path,
        };
        let session = match validate(form, &ctx) {
            Ok(session) => session,
            Err(errors) => {
                log::info!("Invalid Profiler arguments");
                store.notify_user(args::errors_text(&errors), NotificationKind::Error);
                return;
            }
        };
        log::debug!("profiling {session:?}");

        let (tx, rx) = async_channel::unbounded();
        let display = session.display.clone();
        let form = session.form.clone();
        let handle = match run::start(session, Path::new(run::LOG_DIR), tx) {
            Ok(handle) => handle,
            Err(e) => {
                log::error!("profiler exec failed {e}");
                store.notify_user(
                    tr("Failed to execute profiling target."),
                    NotificationKind::Error,
                );
                return;
            }
        };
        store.dispatch(Action::Profiler(ProfilerAction::Started(Box::new(
            RunStart {
                display,
                form,
                logs: handle.logs.clone(),
            },
        ))));
        self.0.handle.replace(Some(handle));

        let this = Rc::downgrade(&self.0);
        let store = store.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = rx.recv().await {
                match event {
                    RunEvent::Exec { pid } => {
                        store.dispatch(Action::Profiler(ProfilerAction::Exec(pid)))
                    }
                    RunEvent::Tick(seconds) => {
                        store.dispatch(Action::Profiler(ProfilerAction::Tick(seconds)))
                    }
                    RunEvent::Done(result) => {
                        if let Some(inner) = this.upgrade() {
                            inner.handle.take();
                        }
                        let succeeded = result.is_ok();
                        if let Err(e) = result {
                            log::error!("profiling failed: {e}");
                            let message = if e.is_init() {
                                "Failed to initialize profiler backend."
                            } else {
                                "Failed to execute profiling target."
                            };
                            store.notify_user(tr(message), NotificationKind::Error);
                        }
                        store.dispatch(Action::Profiler(ProfilerAction::Done { succeeded }));
                        break;
                    }
                }
            }
        });
    }

    /// Stop button: kill the target; fapolicyd is restored when the run ends.
    pub fn stop(&self) {
        if let Some(handle) = self.0.handle.borrow().as_ref() {
            handle.kill();
            self.0
                .store
                .dispatch(Action::Profiler(ProfilerAction::Stopping));
        }
    }

    /// Application exit: stop a running target and wait (bounded) for the run to
    /// stop the profiling instance and restart fapolicyd, so neither is left in
    /// the wrong state. The Python UI exited without waiting.
    pub fn shutdown(&self) {
        let Some(handle) = self.0.handle.borrow_mut().take() else {
            return;
        };
        log::info!("stopping the profiling session before exit");
        handle.kill();
        let started = Instant::now();
        while !handle.is_finished() && started.elapsed() < SHUTDOWN_WAIT {
            thread::sleep(Duration::from_millis(100));
        }
        if !handle.is_finished() {
            log::warn!("profiling session still running at exit");
        }
    }
}
