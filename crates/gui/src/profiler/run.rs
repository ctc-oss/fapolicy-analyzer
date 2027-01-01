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

//! One profiling run on a worker thread, replacing `PyProfiler.profile_all` in
//! fapolicy-pyo3: stop fapolicyd, start the profiling instance
//! (`fapolicy_daemon::profiler::Profiler`), run the target, put fapolicyd back.
//!
//! The target's stdout and stderr go straight to their log files instead of pipes
//! read after it exits, so a chatty target cannot fill a pipe and hang.

use std::fs::File;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fapolicy_daemon::profiler::Profiler;
use thiserror::Error;

use super::args::Session;

/// The fapolicyd binary the profiling instance runs (`Daemon::start`).
pub const FAPOLICYD: &str = "/usr/sbin/fapolicyd";
/// Where the logs go (`PyProfiler::new`).
pub const LOG_DIR: &str = "/var/tmp";
const POLL: Duration = Duration::from_millis(200);

/// The three files a run writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogPaths {
    /// fapolicyd's debug output: the events to analyze.
    pub events: PathBuf,
    pub stdout: PathBuf,
    pub stderr: PathBuf,
}

impl LogPaths {
    /// `<dir>/.fapa<epoch>.{events,stdout,stderr}`, as the Python backend named them.
    pub fn in_dir(dir: &Path, epoch: u64) -> LogPaths {
        let path = |suffix: &str| dir.join(format!(".fapa{epoch}.{suffix}"));
        LogPaths {
            events: path("events"),
            stdout: path("stdout"),
            stderr: path("stderr"),
        }
    }
}

#[derive(Debug, Error)]
pub enum RunError {
    #[error("{FAPOLICYD} is not installed")]
    NoFapolicyd,
    #[error("failed to start the profiling daemon: {0}")]
    Activate(String),
    #[error("failed to run the target: {0}")]
    Exec(#[source] io::Error),
    #[error("failed to wait for the target: {0}")]
    Wait(#[source] io::Error),
}

impl RunError {
    /// Whether the backend failed before the target could run (`PROFILER_INIT_ERROR`)
    /// rather than the target itself (`PROFILER_EXEC_ERROR`).
    pub fn is_init(&self) -> bool {
        matches!(self, RunError::NoFapolicyd | RunError::Activate(_))
    }
}

/// Progress reported to the main loop.
#[derive(Debug)]
pub enum RunEvent {
    /// The target is running.
    Exec { pid: u32 },
    /// Whole seconds since the target started.
    Tick(u64),
    /// The run is over and fapolicyd is back in its previous state.
    Done(Result<(), RunError>),
}

/// A running profiling session.
pub struct RunHandle {
    kill: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    pub logs: LogPaths,
}

impl RunHandle {
    /// Ask the target to stop (`ProcHandle.kill`).
    pub fn kill(&self) {
        self.kill.store(true, Ordering::Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }
}

/// Create the log files and start the run on a worker. Events go to `events`.
pub fn start(
    session: Session,
    log_dir: &Path,
    events: async_channel::Sender<RunEvent>,
) -> io::Result<RunHandle> {
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let logs = LogPaths::in_dir(log_dir, epoch);
    // created up front so a bad log directory fails the start, as in Python
    File::create(&logs.events)?;
    let stdout = File::create(&logs.stdout)?;
    let stderr = File::create(&logs.stderr)?;

    let kill = Arc::new(AtomicBool::new(false));
    let thread = {
        let kill = Arc::clone(&kill);
        let events_log = logs.events.clone();
        thread::Builder::new()
            .name("profiler".into())
            .spawn(move || {
                let result = run(&session, events_log, stdout, stderr, &kill, &events);
                let _ = events.send_blocking(RunEvent::Done(result));
            })?
    };
    Ok(RunHandle { kill, thread, logs })
}

fn run(
    session: &Session,
    events_log: PathBuf,
    stdout: File,
    stderr: File,
    kill: &AtomicBool,
    events: &async_channel::Sender<RunEvent>,
) -> Result<(), RunError> {
    // The profiling instance is started by a thread that unwraps the spawn, so a
    // missing binary would only show as a panic on stderr.
    if !Path::new(FAPOLICYD).exists() {
        return Err(RunError::NoFapolicyd);
    }
    let mut profiler = Profiler::new();
    profiler.events_log = Some(events_log);
    profiler
        .activate_with_rules(None)
        .map_err(|e| RunError::Activate(e.to_string()))?;

    let result = run_target(session, stdout, stderr, kill, events);

    if let Err(e) = profiler.deactivate() {
        log::warn!("profiler deactivate failed: {e}");
    }
    result
}

fn run_target(
    session: &Session,
    stdout: File,
    stderr: File,
    kill: &AtomicBool,
    events: &async_channel::Sender<RunEvent>,
) -> Result<(), RunError> {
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
    let mut child = command.spawn().map_err(RunError::Exec)?;
    let _ = events.send_blocking(RunEvent::Exec { pid: child.id() });

    let started = Instant::now();
    let mut last_tick = 0;
    let mut killed = false;
    loop {
        if child.try_wait().map_err(RunError::Wait)?.is_some() {
            return Ok(());
        }
        if kill.load(Ordering::Relaxed) && !killed {
            killed = true;
            if let Err(e) = child.kill() {
                log::warn!("failed to kill profiling target: {e}");
            }
        }
        thread::sleep(POLL);
        let seconds = started.elapsed().as_secs();
        if seconds > last_tick {
            last_tick = seconds;
            let _ = events.send_blocking(RunEvent::Tick(seconds));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_names() {
        let logs = LogPaths::in_dir(Path::new("/var/tmp"), 42);
        assert_eq!(logs.events, PathBuf::from("/var/tmp/.fapa42.events"));
        assert_eq!(logs.stderr, PathBuf::from("/var/tmp/.fapa42.stderr"));
    }

    #[test]
    fn target_output_goes_to_files_and_can_be_killed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("out");
        let err = dir.path().join("err");
        let session = Session {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "echo hello; echo oops >&2; sleep 30".into()],
            display: "sh".into(),
            uid: None,
            gid: None,
            pwd: dir.path().to_path_buf(),
            env: vec![],
            form: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        let kill = Arc::new(AtomicBool::new(false));
        let killer = Arc::clone(&kill);
        let worker = thread::spawn(move || {
            run_target(
                &session,
                File::create(&out).expect("out"),
                File::create(&err).expect("err"),
                &killer,
                &tx,
            )
        });
        assert!(matches!(rx.recv_blocking(), Ok(RunEvent::Exec { .. })));
        assert!(matches!(rx.recv_blocking(), Ok(RunEvent::Tick(1))));
        kill.store(true, Ordering::Relaxed);
        worker.join().expect("join").expect("run");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("out")).expect("read"),
            "hello\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("err")).expect("read"),
            "oops\n"
        );
    }
}
