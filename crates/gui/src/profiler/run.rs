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

//! One worker owns the daemon, the target and any reloads until restoration.
//! No other thread writes policy files or borrows the backend session.

use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use async_channel::{Receiver, Sender};
use fapolicy_daemon::error::Error;
use fapolicy_daemon::profiler::{run_target, Profiler};
use fapolicy_rules::db::DB;
use tempfile::TempDir;
use thiserror::Error;

use super::args::Session;

pub const LOG_DIR: &str = "/var/tmp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogPaths {
    pub events: PathBuf,
    pub stdout: PathBuf,
    pub stderr: PathBuf,
}

impl LogPaths {
    fn in_dir(dir: &Path) -> Self {
        Self {
            events: dir.join("events"),
            stdout: dir.join("stdout"),
            stderr: dir.join("stderr"),
        }
    }
}

#[derive(Debug, Error)]
pub enum RunError {
    #[error("{0}")]
    Activate(Error),
    #[error("{0}")]
    Exec(Error),
    #[error("The profiling worker stopped unexpectedly. Check the service and policy.")]
    Worker,
}

#[derive(Debug)]
pub enum RunEvent {
    Exec {
        pid: u32,
    },
    Tick(u64),
    Reloaded(Result<(), String>),
    /// Sent only after the backend has attempted recovery.
    Done(Result<(), RunError>),
}

pub struct RunHandle {
    kill: Arc<AtomicBool>,
    reloads: Sender<DB>,
    thread: JoinHandle<()>,
    pub logs: LogPaths,
}

impl RunHandle {
    pub fn kill(&self) {
        self.kill.store(true, Ordering::Release);
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn reload(&self, rules: DB) -> Result<(), String> {
        if self.kill.load(Ordering::Acquire) {
            return Err("Profiling is stopping".into());
        }
        self.reloads.try_send(rules).map_err(|e| {
            if e.is_closed() {
                "No active profiling session"
            } else {
                "A rule reload is already pending"
            }
            .to_string()
        })
    }
}

impl Drop for RunHandle {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Prepare on a blocking worker. A private directory reserves all three
/// names, but only Profiler::activate_cancellable creates the event file.
pub(super) struct Prepared {
    dir: TempDir,
    stdout: File,
    stderr: File,
}

impl Prepared {
    pub(super) fn new(parent: &Path) -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix(".fapa-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(parent)?;
        let logs = LogPaths::in_dir(dir.path());
        let output = |path: &Path| {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
        };
        Ok(Self {
            stdout: output(&logs.stdout)?,
            stderr: output(&logs.stderr)?,
            dir,
        })
    }

    pub(super) fn start(self, session: Session, events: Sender<RunEvent>) -> io::Result<RunHandle> {
        let logs = LogPaths::in_dir(self.dir.path());
        let kill = Arc::new(AtomicBool::new(false));
        let (reloads, requests) = async_channel::bounded(1);
        let thread = {
            let kill = kill.clone();
            thread::Builder::new()
                .name("profiler".into())
                .spawn(move || {
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        self.run(session, &kill, &events, requests)
                    }))
                    .unwrap_or(Err(RunError::Worker));
                    if let Err(error) = &result {
                        // The last-resort application shutdown may no longer pump GTK.
                        log::error!("profiling failed: {error}");
                    }
                    let _ = events.send_blocking(RunEvent::Done(result));
                })?
        };
        Ok(RunHandle {
            kill,
            thread,
            reloads,
            logs,
        })
    }

    fn run(
        self,
        session: Session,
        kill: &AtomicBool,
        events: &Sender<RunEvent>,
        reloads: Receiver<DB>,
    ) -> Result<(), RunError> {
        let mut profiler = Profiler::new();
        profiler.events_log = Some(self.dir.path().join("events"));
        if let Err(error) = profiler.activate_cancellable(None, kill) {
            // Activation already calls finish. A combined recovery failure is
            // a distinct error and must be shown even when Stop was pressed.
            if matches!(&error, Error::IOError(e) if e.kind() == io::ErrorKind::Interrupted)
                && kill.load(Ordering::Acquire)
            {
                return Ok(());
            }
            return Err(RunError::Activate(error));
        }

        let mut command = target(&session, self.stdout, self.stderr);
        let mut dir = Some(self.dir);
        let result = run_target(
            &mut command,
            kill,
            || {
                if let Ok(db) = reloads.try_recv() {
                    let result = if kill.load(Ordering::Acquire) {
                        Err("Profiling is stopping".into())
                    } else {
                        profiler.reload(&db).map_err(|e| e.to_string())
                    };
                    let _ = events.send_blocking(RunEvent::Reloaded(result));
                }
                profiler.is_active()
            },
            |pid, elapsed| {
                let event = if elapsed == 0 {
                    // Only publish paths for a capture that actually started.
                    if let Some(dir) = dir.take() {
                        let _ = dir.keep();
                    }
                    RunEvent::Exec { pid }
                } else {
                    RunEvent::Tick(elapsed)
                };
                let _ = events.send_blocking(event);
            },
        );
        reloads.close();
        if reloads.try_recv().is_ok() {
            let _ = events.send_blocking(RunEvent::Reloaded(Err(
                "The profiling session ended before rules were submitted".into(),
            )));
        }
        profiler.finish(result).map_err(RunError::Exec)
    }
}

/// Blocking setup for callers outside the GTK main loop.
pub fn start(session: Session, log_dir: &Path, events: Sender<RunEvent>) -> io::Result<RunHandle> {
    Prepared::new(log_dir)?.start(session, events)
}

fn target(session: &Session, stdout: File, stderr: File) -> Command {
    let mut command = Command::new(&session.program);
    command
        .args(&session.args)
        .current_dir(&session.pwd)
        .envs(session.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    if let Some(gid) = session.gid {
        command.gid(gid);
    }
    if let Some(uid) = session.uid {
        command.uid(uid);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn log_names() -> io::Result<()> {
        let parent = tempfile::tempdir()?;
        let old = parent.path().join("events");
        fs::write(&old, "previous capture")?;
        let a = Prepared::new(parent.path())?;
        let b = Prepared::new(parent.path())?;
        assert_ne!(a.dir.path(), b.dir.path());
        let logs = LogPaths::in_dir(a.dir.path());
        assert!(!logs.events.exists());
        for (path, mode) in [
            (a.dir.path(), 0o700),
            (&logs.stdout, 0o600),
            (&logs.stderr, 0o600),
        ] {
            assert_eq!(path.metadata()?.permissions().mode() & 0o777, mode);
        }
        drop(a);
        assert!(!logs.stdout.exists());
        assert_eq!(fs::read_to_string(old)?, "previous capture");
        Ok(())
    }

    fn shell(parent: &Path, script: &str) -> Session {
        Session {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            display: "sh".into(),
            uid: None,
            gid: None,
            pwd: parent.into(),
            env: vec![("CHECK_OUTPUT".into(), "hello".into())],
            form: Default::default(),
        }
    }

    #[test]
    fn target_output_goes_to_files_and_can_be_killed() -> Result<(), Error> {
        let parent = tempfile::tempdir()?;
        let files = Prepared::new(parent.path())?;
        let session = shell(
            parent.path(),
            "echo $CHECK_OUTPUT; echo oops >&2; exec sleep 30",
        );
        let mut command = target(&session, files.stdout, files.stderr);
        let kill = AtomicBool::new(false);
        let mut ticks = vec![];
        run_target(
            &mut command,
            &kill,
            || true,
            |_, elapsed| {
                ticks.push(elapsed);
                if elapsed == 1 {
                    kill.store(true, Ordering::Release);
                }
            },
        )?;
        assert_eq!(ticks, [0, 1]);
        assert_eq!(
            fs::read_to_string(files.dir.path().join("stdout"))?,
            "hello\n"
        );
        assert_eq!(
            fs::read_to_string(files.dir.path().join("stderr"))?,
            "oops\n"
        );
        Ok(())
    }

    #[test]
    fn failed_target_and_early_stop_are_distinct() -> Result<(), Error> {
        let parent = tempfile::tempdir()?;
        let session = shell(parent.path(), "exit 7");
        let files = Prepared::new(parent.path())?;
        let mut command = target(&session, files.stdout, files.stderr);
        let kill = AtomicBool::new(true);
        run_target(
            &mut command,
            &kill,
            || false,
            |_, _| panic!("launched after stop"),
        )?;
        kill.store(false, Ordering::Release);
        let err = run_target(&mut command, &kill, || true, |_, _| {}).expect_err("nonzero exit");
        assert!(err.to_string().contains('7'));
        Ok(())
    }
}
