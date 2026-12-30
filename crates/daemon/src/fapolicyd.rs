/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

// todo;; tracking the fapolicyd specific bits in here to determine if bindings are worthwhile

use crate::error::Error;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub const TRUST_LMDB_PATH: &str = "/var/lib/fapolicyd";
pub const TRUST_LMDB_NAME: &str = "trust.db";
pub const TRUST_DIR_PATH: &str = "/etc/fapolicyd/trust.d";
pub const TRUST_FILE_PATH: &str = "/etc/fapolicyd/fapolicyd.trust";
pub const RULES_FILE_PATH: &str = "/etc/fapolicyd/rules.d";
pub const COMPILED_RULES_PATH: &str = "/etc/fapolicyd/compiled.rules";
pub const CONFIG_FILE_PATH: &str = "/etc/fapolicyd/fapolicyd.conf";
pub const TRUST_FILTER_FILE_PATH: &str = "/etc/fapolicyd/fapolicyd-filter.conf";
pub const RPM_DB_PATH: &str = "/var/lib/rpm";
pub const FIFO_PIPE: &str = "/run/fapolicyd/fapolicyd.fifo";
pub const START_POLLING_EVENTS_MESSAGE: &str = "Starting to listen for events";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Version {
    Unknown,
    Release { major: u8, minor: u8, patch: u8 },
}

/// The profiling session owns this foreground child until it has been reaped.
#[derive(Default)]
pub(crate) struct Daemon(Option<Child>);

impl Daemon {
    pub fn active(&mut self) -> io::Result<bool> {
        match &mut self.0 {
            Some(child) => Ok(child.try_wait()?.is_none()),
            None => Ok(false),
        }
    }

    pub fn start(
        &mut self,
        program: &Path,
        events: File,
        cancelled: &AtomicBool,
        timeout: Duration,
    ) -> Result<(), Error> {
        let child = self.0.insert(
            Command::new(program)
                .args(["--debug", "--permissive", "--no-details"])
                .stderr(events.try_clone()?)
                .spawn()
                .map_err(|e| {
                    io::Error::new(e.kind(), format!("starting {}: {e}", program.display()))
                })?,
        );

        // Read at an explicit offset. The cloned descriptor shares its seek
        // position with the daemon, and a line may straddle several writes.
        let deadline = Instant::now() + timeout;
        let mut offset = 0;
        let mut tail = Vec::new();
        let mut buf = [0; 4096];
        let ready = START_POLLING_EVENTS_MESSAGE.as_bytes();
        while Instant::now() < deadline {
            if cancelled.load(Ordering::Relaxed) {
                return Err(
                    io::Error::new(io::ErrorKind::Interrupted, "profiling cancelled").into(),
                );
            }
            let n = events.read_at(&mut buf, offset)?;
            offset += n as u64;
            tail.extend_from_slice(&buf[..n]);
            if let Some(status) = child.try_wait()? {
                self.0 = None;
                let mut message = format!("Profiling daemon exited before readiness ({status})");
                // The daemon may have written its last diagnostic between
                // read_at and try_wait. Recheck the bounded tail after exit.
                let end = events.metadata().map(|m| m.len()).unwrap_or(offset);
                let start = end.saturating_sub(buf.len() as u64);
                let detail = match events.read_at(&mut buf, start) {
                    Ok(n) => &buf[..n],
                    Err(_) => &tail[..],
                };
                let detail = String::from_utf8_lossy(detail);
                if !detail.trim().is_empty() {
                    message.push_str(": ");
                    message.push_str(detail.trim());
                }
                return Err(Error::ServiceCheckFailure(message));
            }
            if tail.windows(ready.len()).any(|w| w == ready) {
                return Ok(());
            }
            if tail.len() > 1024 {
                tail.drain(..tail.len() - 1024);
            }
            if n == 0 {
                thread::sleep(Duration::from_millis(50));
            }
        }
        Err(Error::NotReady)
    }

    pub fn stop(&mut self) -> Result<(), Error> {
        let Some(mut child) = self.0.take() else {
            return Ok(());
        };
        if let Some(status) = child.try_wait()? {
            return Err(Error::ServiceCheckFailure(format!(
                "Profiling daemon exited unexpectedly ({status})"
            )));
        }
        // SAFETY: this is our unreaped child. Give it time to drain pending
        // events and remove its PID file and sockets before restoring systemd.
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
        child.kill()?;
        child.wait()?;
        Err(Error::NotStopped)
    }
}
