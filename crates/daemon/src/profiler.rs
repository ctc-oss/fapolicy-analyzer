/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::error::Error;
use crate::fapolicyd::{Daemon, COMPILED_RULES_PATH};
use crate::svc::{wait_for_service, State};
use crate::{cli, pipe, svc};
use fapolicy_rules::db::DB;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempDir, TempPath};

/// Serialize profiling and deployment, even across separate analyzer processes.
/// Hold the returned descriptor until the service has been restored.
pub fn lock_policy(directory: &Path) -> io::Result<File> {
    let file = File::open(directory)?;
    // SAFETY: file owns a valid descriptor for the entire syscall.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::WouldBlock {
            return Err(io::Error::new(
                e.kind(),
                "Another profile or deployment owns this policy",
            ));
        }
        return Err(e);
    }
    Ok(file)
}

trait Service: Send {
    fn state(&self) -> Result<State, Error>;
    fn stop(&self) -> Result<(), Error>;
    fn start(&self) -> Result<(), Error>;
}

impl Service for svc::Handle {
    fn state(&self) -> Result<State, Error> {
        self.state()
    }

    fn stop(&self) -> Result<(), Error> {
        self.stop()?;
        wait_for_service(self, State::Inactive, 10)
    }

    fn start(&self) -> Result<(), Error> {
        self.start()?;
        wait_for_service(self, State::Active, 10)
    }
}

/// A hard link preserves the original bytes, permissions, owner and labels.
/// Taking the snapshot does not open an interval with no policy in place.
struct Snapshot {
    directory: TempDir,
    original: Option<PathBuf>,
}

impl Snapshot {
    fn save(path: &Path) -> io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix(".profile-")
            .tempdir_in(path.parent().unwrap())?;
        let original = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => {
                let backup = directory.path().join("compiled.rules");
                fs::hard_link(path, &backup)?;
                Some(backup)
            }
            Ok(_) => return Err(io::Error::other("Expected a regular compiled.rules file")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(Self {
            directory,
            original,
        })
    }

    fn restore(self, path: &Path) -> io::Result<()> {
        match self.original {
            Some(backup) => fs::rename(&backup, path).map_err(|e| {
                let _ = self.directory.keep();
                io::Error::new(
                    e.kind(),
                    format!(
                        "Restoring {} failed ({e}). Backup retained at {}",
                        path.display(),
                        backup.display()
                    ),
                )
            }),
            None => match fs::remove_file(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            },
        }
    }
}

/// The foreground daemon leaves its reports in RuntimeDirectory. systemd
/// cannot always relabel them on restart under enforcing SELinux. Limit
/// removal to single-link regular reports in the directory we created.
fn remove_runtime(path: &Path, created: &File) -> io::Result<()> {
    let original = created.metadata()?;
    let still_owned = || match fs::symlink_metadata(path) {
        Ok(dir) => Ok(dir.is_dir() && dir.dev() == original.dev() && dir.ino() == original.ino()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    };
    if !still_owned()? {
        return Ok(());
    }
    // Resolve children through the pinned descriptor, never a replacement
    // runtime directory or a symlink installed in its place.
    let dir = PathBuf::from(format!("/proc/self/fd/{}", created.as_raw_fd()));
    for name in ["fapolicyd.state", "fapolicyd.metrics", "fapolicyd.timing"] {
        let report = dir.join(name);
        match fs::symlink_metadata(&report) {
            Ok(meta) if meta.is_file() && meta.nlink() == 1 => fs::remove_file(report)?,
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    if still_owned()? {
        if let Err(e) = fs::remove_dir(path) {
            if !matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            ) {
                return Err(e);
            }
        }
    }
    Ok(())
}

pub struct Profiler {
    daemon: Daemon,
    program: PathBuf,
    service: Box<dyn Service>,
    rules: PathBuf,
    runtime: PathBuf,
    created_runtime: Option<File>,
    lock: Option<File>,
    previous: Option<State>,
    original: Option<Snapshot>,
    timeout: Duration,
    target: fn() -> fapolicy_rules::Target,
    check: fn(&[u8]) -> io::Result<Option<String>>,
    submit: fn() -> Result<(), Error>,
    temporary_log: Option<TempPath>,
    events: Option<File>,
    pub events_log: Option<PathBuf>,
}

impl Default for Profiler {
    fn default() -> Self {
        Self {
            daemon: Daemon::default(),
            program: "/usr/sbin/fapolicyd".into(),
            service: Box::new(svc::Handle::default()),
            rules: COMPILED_RULES_PATH.into(),
            runtime: "/run/fapolicyd".into(),
            created_runtime: None,
            lock: None,
            previous: None,
            original: None,
            timeout: Duration::from_secs(10),
            target: || crate::version::fapolicyd_version().rules_target(),
            check: cli::check_rules_candidate,
            submit: pipe::reload_rules,
            temporary_log: None,
            events: None,
            events_log: None,
        }
    }
}

impl Profiler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&mut self) -> bool {
        self.previous.is_some() && matches!(self.daemon.active(), Ok(true))
    }

    pub fn activate(&mut self) -> Result<PathBuf, Error> {
        self.activate_with_rules(None)
    }

    pub fn activate_with_rules(&mut self, db: Option<&DB>) -> Result<PathBuf, Error> {
        self.activate_cancellable(db, &AtomicBool::new(false))
    }

    pub fn activate_cancellable(
        &mut self,
        db: Option<&DB>,
        cancelled: &AtomicBool,
    ) -> Result<PathBuf, Error> {
        if self.lock.is_some() {
            return Err(Error::ProfilerAlreadyActive);
        }
        self.lock = Some(lock_policy(self.rules.parent().unwrap())?);
        match self.start(db, cancelled) {
            Ok(path) => Ok(path),
            Err(error) => self.finish(Err(error)),
        }
    }

    fn start(&mut self, db: Option<&DB>, cancelled: &AtomicBool) -> Result<PathBuf, Error> {
        let candidate = db.map(|db| self.candidate(db)).transpose()?;
        let (events, path) = if let Some(path) = self.events_log.as_ref() {
            let events = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            (events, path.clone())
        } else {
            let (file, path) = NamedTempFile::new()?.into_parts();
            let name = path.to_path_buf();
            self.temporary_log = Some(path);
            (file, name)
        };

        if cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "profiling cancelled").into());
        }
        match self.service.state()? {
            State::Active => {
                self.previous = Some(State::Active);
                self.service.stop()?;
            }
            State::Inactive => self.previous = Some(State::Inactive),
            state => {
                return Err(Error::ServiceCheckFailure(format!(
                    "Cannot profile with service {state:?}"
                )))
            }
        }

        // systemd removes RuntimeDirectory on stop. The foreground daemon
        // needs its PID directory before it sets up FIFO ownership and mode.
        match fs::DirBuilder::new().mode(0o770).create(&self.runtime) {
            Ok(()) => {
                self.created_runtime = Some(
                    OpenOptions::new()
                        .read(true)
                        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                        .open(&self.runtime)?,
                );
            }
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&self.runtime)?.is_dir() => {}
            Err(e) => return Err(e.into()),
        }
        if let Some(bytes) = candidate.as_deref() {
            self.install(bytes)?;
        }
        self.daemon
            .start(&self.program, events.try_clone()?, cancelled, self.timeout)?;
        self.events = Some(events);
        self.note("permissive session started", candidate.as_deref())?;
        Ok(path)
    }

    fn candidate(&self, db: &DB) -> Result<Vec<u8>, Error> {
        if self.rules.with_file_name("fapolicyd.rules").try_exists()? {
            return Err(
                io::Error::other("Legacy fapolicyd.rules shadows profiling overrides").into(),
            );
        }
        let bytes = db.checked_candidate((self.target)())?;
        if let Some(reason) = (self.check)(&bytes)? {
            log::warn!("Profiling with analyzer validation only: {reason}");
        }
        Ok(bytes)
    }

    // The marker is deliberately outside the daemon event grammar. Never
    // attach a candidate hash to events just because the FIFO write worked.
    fn note(&mut self, message: &str, bytes: Option<&[u8]>) -> io::Result<()> {
        if let Some(log) = &mut self.events {
            let candidate = bytes
                .map(fapolicy_util::sha::sha256_digest)
                .transpose()
                .map_err(io::Error::other)?
                .map(|hash| format!(" candidate-sha256={hash}"))
                .unwrap_or_default();
            let line = format!("# profiler {message}{candidate} active-policy=unknown\n");
            log.write_all(line.as_bytes())?;
        }
        Ok(())
    }

    fn install(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let mut staged = NamedTempFile::new_in(self.rules.parent().unwrap())?;
        staged.write_all(bytes)?;
        // After dropping privileges the daemon must be able to reload.
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
        if self.original.is_none() {
            self.original = Some(Snapshot::save(&self.rules)?);
        }
        staged.persist(&self.rules).map_err(|e| e.error)?;
        Ok(())
    }

    /// A successful write identifies only the submitted candidate. It does
    /// not establish when, or even whether, a particular policy became active.
    pub fn reload(&mut self, db: &DB) -> Result<(), Error> {
        if !self.is_active() {
            return Err(Error::ServiceCheckFailure(
                "No active profiling session".into(),
            ));
        }
        let bytes = self.candidate(db)?;
        if !self.is_active() {
            return Err(Error::ServiceCheckFailure(
                "Profiling daemon exited during validation".into(),
            ));
        }
        let prior = Snapshot::save(&self.rules)?;
        self.note("reload requested", Some(&bytes))?;
        self.install(&bytes)?;
        if let Err(error) = (self.submit)() {
            prior.restore(&self.rules)?;
            self.note("reload submission failed", Some(&bytes))?;
            return Err(error);
        }
        self.note("reload submitted", Some(&bytes))?;
        Ok(())
    }

    /// Always surface recovery failures, even when the target itself failed.
    pub fn finish<T>(&mut self, result: Result<T, Error>) -> Result<T, Error> {
        match (result, self.deactivate()) {
            (Err(error), Err(cleanup)) => Err(Error::ServiceCheckFailure(format!(
                "{error}. Recovery failed: {cleanup}"
            ))),
            (_, Err(error)) => Err(error),
            (result, Ok(_)) => result,
        }
    }

    fn unlock(&mut self) {
        if let Some(lock) = self.lock.take() {
            // A concurrent fork elsewhere in the application may still have
            // the descriptor until exec. Release before dropping our copy.
            unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN) };
        }
    }

    pub fn deactivate(&mut self) -> Result<State, Error> {
        let Some(state) = self.previous.take() else {
            self.unlock();
            return Ok(State::Inactive);
        };
        let mut failures = Vec::new();
        if let Err(e) = self.daemon.stop() {
            failures.push(e.to_string());
        }
        self.events = None;
        if let Some(created) = self.created_runtime.take() {
            if let Err(error) = remove_runtime(&self.runtime, &created) {
                failures.push(format!("Removing profiling runtime directory: {error}"));
            }
        }
        let restored = self
            .original
            .take()
            .map(|backup| backup.restore(&self.rules))
            .transpose();
        if let Err(e) = restored {
            failures.push(e.to_string());
        } else if state == State::Active {
            if let Err(e) = self.service.start() {
                failures.push(format!("Restoring fapolicyd service: {e}"));
            }
        }
        self.unlock();
        if failures.is_empty() {
            Ok(state)
        } else {
            Err(Error::ServiceCheckFailure(failures.join(". ")))
        }
    }
}

impl Drop for Profiler {
    fn drop(&mut self) {
        if let Err(error) = self.deactivate() {
            log::error!("Profiler recovery failed: {error}");
        }
    }
}

/// Supervise the target in the same worker that owns the session. Both the
/// CLI and PyO3 must cancel the target if the profiling daemon disappears.
pub fn run_target(
    command: &mut Command,
    cancelled: &AtomicBool,
    mut active: impl FnMut() -> bool,
    mut observe: impl FnMut(u32, u64),
) -> Result<(), Error> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }
    if !active() {
        return Err(Error::ServiceCheckFailure(
            "Profiling daemon exited before target launch".into(),
        ));
    }
    let mut child = command.spawn().map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Launching {:?}: {e}", command.get_program()),
        )
    })?;
    let started = Instant::now();
    observe(child.id(), 0);
    let mut last = 0;
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() && !cancelled.load(Ordering::Relaxed) {
                return Err(Error::ServiceCheckFailure(format!(
                    "Profiling target exited with {status}"
                )));
            }
            return Ok(());
        }
        if cancelled.load(Ordering::Relaxed) || !active() {
            child.kill()?;
            child.wait()?;
            if cancelled.load(Ordering::Relaxed) {
                return Ok(());
            }
            return Err(Error::ServiceCheckFailure(
                "Profiling daemon exited during capture".into(),
            ));
        }
        let now = started.elapsed().as_secs();
        if now > last {
            observe(child.id(), now);
            last = now;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests;
