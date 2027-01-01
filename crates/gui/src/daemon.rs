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

//! Online fapolicyd status and control, replacing the ONLINE half of `fapd_manager.py`.
//!
//! All D-Bus calls are blocking, so they run on GIO's blocking pool and are awaited
//! from the main loop. The profiling instance (FapdMode.PROFILING) is not here yet;
//! it moves over with the profiler page.

use std::time::Duration;

use fapolicy_daemon::svc::Handle;
use gtk::{gio, glib};

use crate::store::{Action, NotificationKind, Store};
use crate::strings;

/// How often the monitor polls systemd (the Python thread used 5 seconds).
pub const MONITOR_INTERVAL: Duration = Duration::from_secs(5);

/// `ServiceStatus` in fapd_manager.py.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FapdStatus {
    Running,
    Stopped,
    /// Not installed, not loaded, or the query failed.
    #[default]
    Unknown,
}

impl FapdStatus {
    /// Status light icon (same icon names the Python UI used).
    pub fn icon_name(self) -> &'static str {
        match self {
            FapdStatus::Running => "emblem-default",
            FapdStatus::Stopped => "process-stop",
            FapdStatus::Unknown => "edit-delete",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            FapdStatus::Running => "running",
            FapdStatus::Stopped => "stopped",
            FapdStatus::Unknown => "unknown",
        }
    }

    /// Which of (start, stop) may be offered given permission to control the daemon.
    pub fn controls_enabled(self, permitted: bool) -> (bool, bool) {
        match (permitted, self) {
            (true, FapdStatus::Running) => (false, true),
            (true, FapdStatus::Stopped) => (true, false),
            _ => (false, false),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Start,
    Stop,
}

/// Handle to the online fapolicyd service. Cheap to clone.
#[derive(Clone)]
pub struct Daemon {
    handle: Handle,
    control_permitted: bool,
}

impl Daemon {
    pub fn new(control_permitted: bool) -> Daemon {
        log::info!("fapolicyd control permitted: {control_permitted}");
        Daemon {
            handle: Handle::default(),
            control_permitted,
        }
    }

    pub fn control_permitted(&self) -> bool {
        self.control_permitted
    }

    /// Query systemd for the service status.
    pub async fn status(&self) -> FapdStatus {
        let handle = self.handle.clone();
        gio::spawn_blocking(move || query(&handle))
            .await
            .unwrap_or_else(|_| {
                log::warn!("fapolicyd status query panicked");
                FapdStatus::Unknown
            })
    }

    /// Query the status and publish it to the store.
    pub async fn refresh(&self, store: &Store) -> FapdStatus {
        let status = self.status().await;
        store.dispatch(Action::DaemonStatusChanged(status));
        status
    }

    pub async fn start(&self, store: &Store) {
        self.control(Command::Start, store).await;
    }

    pub async fn stop(&self, store: &Store) {
        self.control(Command::Stop, store).await;
    }

    async fn control(&self, command: Command, store: &Store) {
        if !self.control_permitted {
            log::warn!("fapolicyd {command:?} requires root");
            return;
        }
        if store.state().daemon_status == FapdStatus::Unknown {
            log::warn!("fapolicyd {command:?} ignored, service status unknown");
            return;
        }

        // Serialize manual controls with deployment and rollback.
        let _reservation = store.mutation().await;
        if store.state().profiler.is_running() {
            log::warn!("The profiler owns the service");
            return;
        }
        let handle = self.handle.clone();
        let result = gio::spawn_blocking(move || match command {
            Command::Start => handle.start(),
            Command::Stop => handle.stop(),
        })
        .await;

        match result {
            Ok(Ok(())) => log::info!("fapolicyd {command:?} requested"),
            Ok(Err(e)) => {
                log::error!("fapolicyd {command:?} failed: {e:?}");
                let text = match command {
                    Command::Start => strings::fapd_start_error(),
                    Command::Stop => strings::fapd_stop_error(),
                };
                store.notify_user(text, NotificationKind::Error);
            }
            Err(_) => log::error!("fapolicyd {command:?} panicked"),
        }

        // Reflect the change right away instead of waiting for the next poll.
        self.refresh(store).await;
    }

    /// Poll the service status forever, publishing changes to the store.
    /// Abort the returned handle to stop monitoring.
    pub fn spawn_monitor(&self, store: Store) -> glib::JoinHandle<()> {
        let daemon = self.clone();
        glib::spawn_future_local(async move {
            log::debug!("starting fapolicyd monitor");
            loop {
                glib::timeout_future(MONITOR_INTERVAL).await;
                daemon.refresh(&store).await;
            }
        })
    }
}

fn query(handle: &Handle) -> FapdStatus {
    match handle.valid() {
        Ok(true) => match handle.active() {
            Ok(true) => FapdStatus::Running,
            Ok(false) => FapdStatus::Stopped,
            Err(e) => {
                log::warn!("fapolicyd active check failed: {e:?}");
                FapdStatus::Unknown
            }
        },
        Ok(false) => FapdStatus::Unknown,
        Err(e) => {
            log::debug!("fapolicyd unit check failed: {e:?}");
            FapdStatus::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_follow_status() {
        assert_eq!(FapdStatus::Running.controls_enabled(true), (false, true));
        assert_eq!(FapdStatus::Stopped.controls_enabled(true), (true, false));
        assert_eq!(FapdStatus::Unknown.controls_enabled(true), (false, false));
    }

    #[test]
    fn no_controls_without_permission() {
        assert_eq!(FapdStatus::Running.controls_enabled(false), (false, false));
        assert_eq!(FapdStatus::Stopped.controls_enabled(false), (false, false));
    }
}
