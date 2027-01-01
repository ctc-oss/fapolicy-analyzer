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
use std::time::{Duration, Instant};

use gtk::{gio, glib};

use crate::daemon::Daemon;
use crate::i18n::tr;
use crate::privilege;
use crate::store::{Action, NotificationKind, ProfilerAction, ProfilerPhase, Store};
use args::{validate, Context, ProfilerForm};
use run::{Prepared, RunError, RunEvent, RunHandle};

const SHUTDOWN_WAIT: Duration = Duration::from_secs(30);

struct Inner {
    store: Store,
    daemon: Daemon,
    handle: RefCell<Option<RunHandle>>,
}

#[derive(Clone)]
pub struct ProfilerService(Rc<Inner>);

impl ProfilerService {
    pub fn new(store: &Store, daemon: &Daemon) -> Self {
        Self(Rc::new(Inner {
            store: store.clone(),
            daemon: daemon.clone(),
            handle: RefCell::default(),
        }))
    }

    pub fn is_running(&self) -> bool {
        self.0.store.state().profiler.is_running()
    }

    pub fn start(&self, form: &ProfilerForm) {
        let store = &self.0.store;
        if store.mutating() || !store.state().can_profile() {
            return;
        }
        let Some(system) = store.state().system.clone() else {
            return;
        };
        // Reserve service ownership synchronously. Editing and saving rules
        // must remain possible, so do not hold the draft lock for the run.
        let form = form.trimmed();
        store.dispatch(Action::Profiler(ProfilerAction::Started(form.clone())));
        let this = self.clone();
        glib::spawn_future_local(async move {
            let preparation = gio::spawn_blocking(move || {
                let gui_path = std::env::var("PATH").unwrap_or_default();
                let ctx = Context {
                    users: &system.users,
                    current_uid: privilege::effective_uid()
                        .ok_or_else(|| tr("Could not determine the current user."))?,
                    path: &gui_path,
                };
                let session = validate(&form, &ctx).map_err(|errors| {
                    log::info!("Invalid Profiler arguments");
                    args::errors_text(&errors)
                })?;
                let files = Prepared::new(Path::new(run::LOG_DIR))
                    .map_err(|e| init_failure(&e.to_string()))?;
                Ok::<_, String>((session, files))
            })
            .await;
            if this.0.store.state().profiler.phase == ProfilerPhase::Stopping {
                this.done(None);
                return;
            }
            let (session, files) = match preparation {
                Ok(Ok(prepared)) => prepared,
                Ok(Err(message)) => return this.done(Some(message)),
                Err(_) => return this.done(Some(tr("Failed to initialize profiler backend."))),
            };
            let display = session.display.clone();
            let (tx, rx) = async_channel::unbounded();
            let handle = match files.start(session, tx) {
                Ok(handle) => handle,
                Err(error) => return this.done(Some(init_failure(&error.to_string()))),
            };
            let logs = handle.logs.clone();
            this.0.handle.replace(Some(handle));
            let store = &this.0.store;
            let error = loop {
                let action = match rx.recv().await {
                    Ok(RunEvent::Exec { pid }) => ProfilerAction::Exec {
                        pid,
                        display: display.clone(),
                        logs: logs.clone(),
                    },
                    Ok(RunEvent::Tick(seconds)) => ProfilerAction::Tick(seconds),
                    Ok(RunEvent::Reloaded(result)) => {
                        this.reload_result(result);
                        ProfilerAction::Reloaded
                    }
                    Ok(RunEvent::Done(result)) => break result.err(),
                    Err(_) => break Some(RunError::Worker),
                };
                store.dispatch(Action::Profiler(action));
            };
            this.0.handle.take();
            // Do not accept another reload while refreshing service state.
            store.dispatch(Action::Profiler(ProfilerAction::Stopping));
            this.0.daemon.refresh(store).await;
            this.done(error.map(|error| match error {
                RunError::Activate(_) => init_failure(&error.to_string()),
                _ => error.to_string(),
            }));
        });
    }

    fn done(&self, error: Option<String>) {
        let error = error.map(|e| e.replace('\0', "�"));
        self.0
            .store
            .dispatch(Action::Profiler(ProfilerAction::Done {
                error: error.clone(),
            }));
        if let Some(error) = error {
            self.0.store.notify_user(error, NotificationKind::Error);
        }
    }

    /// The same worker that owns the session validates and submits a snapshot.
    pub fn reload(&self) {
        let store = &self.0.store;
        if store.mutating() || !store.state().profiler.can_reload() {
            return;
        }
        let Some(system) = store.state().system.clone() else {
            return;
        };
        let result = self
            .0
            .handle
            .borrow()
            .as_ref()
            .ok_or_else(|| tr("No active profiling session"))
            .and_then(|handle| handle.reload(system.rules_db.clone()));
        match result {
            Ok(()) => store.dispatch(Action::Profiler(ProfilerAction::Reloading)),
            Err(e) => self.reload_result(Err(e)),
        }
    }

    fn reload_result(&self, result: Result<(), String>) {
        let (message, kind) = match result {
            Ok(()) => (
                tr("Rules submitted. Active policy is unconfirmed."),
                NotificationKind::Warn,
            ),
            Err(e) => (e.replace('\0', "�"), NotificationKind::Error),
        };
        log::info!("Profiler reload: {message}");
        self.0.store.notify_user(message, kind);
    }

    pub fn stop(&self) {
        if self.is_running() {
            if let Some(handle) = self.0.handle.borrow().as_ref() {
                handle.kill();
            }
            self.0
                .store
                .dispatch(Action::Profiler(ProfilerAction::Stopping));
        }
    }

    /// On normal close, process events until recovery is confirmed. Keep the
    /// window open on a timeout or error so the user can read the diagnostic.
    pub async fn stop_before_close(&self) -> bool {
        if !self.is_running() {
            return true;
        }
        log::info!("stopping the profiling session before exit");
        self.stop();
        let started = Instant::now();
        while self.is_running() {
            if started.elapsed() >= SHUTDOWN_WAIT {
                self.0.store.notify_user(
                    tr("Still waiting for profiler recovery. Check the service before closing."),
                    NotificationKind::Error,
                );
                return false;
            }
            glib::timeout_future(Duration::from_millis(50)).await;
        }
        self.0
            .store
            .state()
            .profiler
            .finished
            .as_ref()
            .is_some_and(|run| run.error.is_none())
    }

    /// Last resort when the application shuts down without a window close.
    pub fn shutdown(&self) {
        let Some(handle) = self.0.handle.borrow_mut().take() else {
            return;
        };
        handle.kill();
        let started = Instant::now();
        while !handle.is_finished() && started.elapsed() < SHUTDOWN_WAIT {
            std::thread::sleep(Duration::from_millis(50));
        }
        if !handle.is_finished() {
            log::error!("profiling session still running at exit");
        }
    }
}

fn init_failure(detail: &str) -> String {
    format!("{} {detail}", tr("Failed to initialize profiler backend."))
}
