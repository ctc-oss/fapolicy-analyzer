/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Typed, synchronous probes. Call from a worker thread, never the GTK event loop.

use crate::fapolicyd::Version;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const CLI: &str = "/usr/sbin/fapolicyd-cli";
mod candidate;
pub use candidate::{check_config_candidate, check_rules_candidate};

/// Only the fixed programs and arguments below are available to callers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Operation {
    DaemonVersion,
    DaemonPackageVersion,
    CliPackageVersion,
    CliHelp,
    CheckConfig,
    CheckRules { path: PathBuf, lint: bool },
    FileTypeExt(PathBuf),
}

impl Operation {
    fn command(&self) -> io::Result<Command> {
        use Operation::*;
        let mut cmd = Command::new(match self {
            DaemonVersion => "/usr/sbin/fapolicyd",
            DaemonPackageVersion | CliPackageVersion => "/usr/bin/rpm",
            _ => CLI,
        });
        match self {
            DaemonVersion => cmd.arg("--version"),
            DaemonPackageVersion => cmd.args(["-q", "--qf", "%{VERSION}\\n", "fapolicyd"]),
            CliPackageVersion => cmd.args(["-qf", "--qf", "%{VERSION}\\n", CLI]),
            CliHelp => cmd.arg("--help"),
            CheckConfig => cmd.arg("--check-config"),
            CheckRules { path, .. } | FileTypeExt(path) => {
                // The CLI pre-processes several flags even after a positional
                // argument. An absolute path cannot be mistaken for a flag.
                if !path.is_absolute() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "expected absolute path",
                    ));
                }
                if let CheckRules { lint, .. } = self {
                    cmd.arg("--check-rules").arg(path);
                    if *lint {
                        cmd.arg("--lint");
                    }
                    &mut cmd
                } else {
                    cmd.arg("--ftype-ext").arg(path)
                }
            }
        };
        Ok(cmd)
    }
}

#[derive(Debug)]
pub struct Output {
    pub operation: Operation,
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    Success,
    Findings,
    Failure,
    Usage,
    PathOrConfig,
    Database,
    RulesOrFilter,
    DaemonIpc,
    IoOrPermission,
    Internal,
    NoOp,
    Unknown(i32),
    Signal(i32),
}

impl Output {
    /// Codes were standardized in fapolicyd-cli 1.4.3. The daemon and RPM
    /// use different conventions, even on the same host.
    pub fn outcome(&self, cli_version: &Version) -> Outcome {
        use Outcome::*;
        let Some(code) = self.status.code() else {
            return Signal(self.status.signal().unwrap_or_default());
        };
        if code == 0 {
            return Success;
        }
        if matches!(
            self.operation,
            Operation::DaemonVersion
                | Operation::DaemonPackageVersion
                | Operation::CliPackageVersion
        ) || !matches!(cli_version, Version::Release { major, minor, patch } if (*major,*minor,*patch) >= (1,4,3))
        {
            return Unknown(code);
        }
        match code {
            // Exit 1 is also a generic failure before linting even starts.
            1 if matches!(self.operation, Operation::CheckRules { lint: true, .. })
                && self
                    .stderr
                    .split(|b| *b == b'\n')
                    .any(|line| line.starts_with(b"Policy lint warning:")) =>
            {
                Findings
            }
            1 => Failure,
            2 => Usage,
            3 => PathOrConfig,
            4 => Database,
            5 => RulesOrFilter,
            6 => DaemonIpc,
            7 => IoOrPermission,
            8 => Internal,
            9 => NoOp,
            _ => Unknown(code),
        }
    }
}

/// Injectable so offline imports and tests need not probe the local system.
pub trait Runner {
    fn run(&self, operation: Operation) -> io::Result<Output>;
}

/// A missing executable, a timeout and excess output are separate I/O
/// errors. Nonzero exits still return both complete output streams.
pub struct SystemRunner {
    timeout: Duration,
    max_bytes: usize,
}

impl Default for SystemRunner {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(5),
            max_bytes: 1024 * 1024,
        }
    }
}

impl Runner for SystemRunner {
    fn run(&self, operation: Operation) -> io::Result<Output> {
        self.execute(operation.command()?, operation)
    }
}

fn capture() -> io::Result<(UnixStream, Stdio)> {
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    Ok((reader, Stdio::from(OwnedFd::from(writer))))
}

impl SystemRunner {
    fn execute(&self, mut command: Command, operation: Operation) -> io::Result<Output> {
        let (out, stdout) = capture()?;
        let (err, stderr) = capture()?;
        let start = Instant::now();
        let mut child = command
            .env_clear()
            .env("LC_ALL", "C")
            .env("PATH", "/usr/sbin:/usr/bin")
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .process_group(0)
            .spawn()?;
        drop(command);
        let result = self.collect(&mut child, operation, start, out, err);
        if result.is_err() {
            // Keep the leader unreaped until both streams close. If a
            // grandchild holds a descriptor open, the deadline still applies.
            // SAFETY: process_group(0) put only this child and its descendants
            // in this group. No successful wait has released the leader PID.
            unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
            let _ = child.wait();
        }
        result
    }

    fn collect(
        &self,
        child: &mut Child,
        operation: Operation,
        start: Instant,
        out: UnixStream,
        err: UnixStream,
    ) -> io::Result<Output> {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let mut streams = [(out, &mut stdout, false), (err, &mut stderr, false)];
        let mut remaining = self.max_bytes;
        let mut buffer = [0; 8192];
        loop {
            if start.elapsed() >= self.timeout {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let mut progress = false;
            for (reader, data, closed) in &mut streams {
                if *closed {
                    continue;
                }
                match reader.read(&mut buffer) {
                    Ok(0) => *closed = true,
                    Ok(n) => {
                        remaining = remaining.checked_sub(n).ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::FileTooLarge,
                                "command output limit exceeded",
                            )
                        })?;
                        data.extend_from_slice(&buffer[..n]);
                        progress = true;
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => return Err(e),
                }
            }
            if streams.iter().all(|s| s.2) {
                if let Some(status) = child.try_wait()? {
                    return Ok(Output {
                        operation,
                        status,
                        stdout,
                        stderr,
                    });
                }
            }
            if !progress {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[cfg(test)]
mod tests;
