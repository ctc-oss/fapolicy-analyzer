/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::system::PySystem;
use fapolicy_analyzer::users::read_users;
use fapolicy_daemon::error::Error;
use fapolicy_daemon::profiler::{run_target, Profiler};
use fapolicy_rules::read::load_rules_db;
use fapolicy_util::tokenize;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::os::unix::prelude::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use tempfile::Builder;

// Keep module-level reload_profiler_rules compatible, without allowing it to
// modify files independently of the session that must ultimately restore them.
static ACTIVE: Mutex<Weak<Mutex<Profiler>>> = Mutex::new(Weak::new());

type EnvVars = HashMap<String, String>;
type CmdArgs = (Command, String);

#[derive(Debug, Default)]
#[pyclass(module = "daemon", name = "Profiler")]
pub struct PyProfiler {
    uid: Option<u32>,
    gid: Option<u32>,
    pwd: Option<PathBuf>,
    env: Option<EnvVars>,
    rules: Option<String>,
    log_dir: Option<String>,
    callback_exec: Option<Py<PyAny>>,
    callback_tick: Option<Py<PyAny>>,
    callback_done: Option<Py<PyAny>>,
    callback_error: Option<Py<PyAny>>,
}

#[pymethods]
impl PyProfiler {
    #[new]
    fn new() -> Self {
        Self {
            log_dir: Some("/var/tmp".to_string()),
            ..Default::default()
        }
    }

    #[setter]
    fn set_uid(&mut self, uid: Option<u32>) {
        self.uid = uid;
    }

    #[setter]
    fn set_user(&mut self, uid_or_uname: Option<&str>) -> PyResult<()> {
        if let Some(uid_or_uname) = uid_or_uname {
            self.uid = if uid_or_uname.starts_with(|x: char| x.is_ascii_alphabetic()) {
                log::debug!("set_user: looking up username {uid_or_uname}");
                Some(
                    read_users()
                        .map_err(|e| PyRuntimeError::new_err(format!("{e:?}")))?
                        .iter()
                        .find(|x| x.name == uid_or_uname)
                        .map(|u| u.uid)
                        .ok_or_else(|| {
                            PyRuntimeError::new_err(format!(
                                "unable to lookup uid by uname {uid_or_uname}"
                            ))
                        })?,
                )
            } else {
                log::debug!("set_user: assigning uid {uid_or_uname}");
                Some(uid_or_uname.parse()?)
            };
        } else {
            self.uid = None;
        }
        Ok(())
    }

    #[setter]
    fn set_gid(&mut self, gid: Option<u32>) {
        self.gid = gid;
    }

    #[setter]
    fn set_pwd(&mut self, path: Option<&str>) {
        self.pwd = path.map(PathBuf::from)
    }

    #[setter]
    fn set_rules(&mut self, path: Option<&str>) {
        self.rules = path.map(String::from)
    }

    /// Accept a dict of String:String KV pairs to set as environment variables
    #[setter]
    fn set_env(&mut self, dict: Option<EnvVars>) {
        self.env = dict;
    }

    #[setter]
    fn set_log_dir(&mut self, path: Option<&str>) {
        self.log_dir = path.map(String::from);
    }

    #[setter]
    fn set_exec_callback(&mut self, f: Py<PyAny>) {
        self.callback_exec = Some(f);
    }

    #[setter]
    fn set_tick_callback(&mut self, f: Py<PyAny>) {
        self.callback_tick = Some(f);
    }

    #[setter]
    fn set_done_callback(&mut self, f: Py<PyAny>) {
        self.callback_done = Some(f);
    }

    #[setter]
    fn set_error_callback(&mut self, f: Py<PyAny>) {
        self.callback_error = Some(f);
    }

    fn profile(&self, target: &str) -> PyResult<ProcHandle> {
        self.profile_all(vec![target.to_owned()])
    }

    // accept callback for exec control (eg kill), and done notification
    fn profile_all(&self, targets: Vec<String>) -> PyResult<ProcHandle> {
        if let Some(pwd) = &self.pwd {
            if !pwd.is_dir() {
                return Err(PyRuntimeError::new_err(format!(
                    "Invalid working directory {}",
                    pwd.display()
                )));
            }
        }
        if targets.is_empty() {
            return Err(PyRuntimeError::new_err("No profiling target"));
        }
        let db = self
            .rules
            .as_deref()
            .map(load_rules_db)
            .transpose()
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        let targets = targets
            .iter()
            .map(|t| self.build(t))
            .collect::<PyResult<Vec<_>>>()?;
        let mut profiler = Profiler::new();
        let (mut stdout, mut stderr) = (None, None);
        if let Some(dir) = self.log_dir.as_deref() {
            let (file, out) = log_file(dir, ".stdout")?;
            stdout = Some((file, out));
            stderr = Some(log_file(dir, ".stderr")?);
            // Only the daemon creates this file, exclusively and mode 0600.
            profiler.events_log = stdout
                .as_ref()
                .map(|(_, path)| path.with_extension("events"));
        }

        let cb_exec = self.callback_exec.clone();
        let cb_tick = self.callback_tick.clone();
        let cb_done = self.callback_done.clone();
        let cb_error = self.callback_error.clone();
        let proc_handle = ProcHandle::default();
        let term = proc_handle.kill_flag.clone();
        let alive = proc_handle.alive_flag.clone();
        let error = proc_handle.error.clone();
        alive.store(true, Ordering::Release);

        let worker = thread::Builder::new()
            .name("profiling".into())
            .spawn(move || {
                let session = Arc::new(Mutex::new(profiler));
                let profile = || -> Result<(), Error> {
                    let path = session
                        .lock()
                        .unwrap()
                        .activate_cancellable(db.as_ref(), &term)?;
                    *ACTIVE.lock().unwrap() = Arc::downgrade(&session);
                    for (mut command, args) in targets {
                        if term.load(Ordering::Relaxed) {
                            break;
                        }
                        command
                            .stdout(redirect(&stdout)?)
                            .stderr(redirect(&stderr)?);
                        run_target(
                            &mut command,
                            &term,
                            || session.lock().unwrap().is_active(),
                            |pid, elapsed| {
                                let handle = ExecHandle::new(
                                    pid,
                                    args.clone(),
                                    term.clone(),
                                    stdout.as_ref().map(|_| path.display().to_string()),
                                    log_name(&stdout),
                                    log_name(&stderr),
                                );
                                if elapsed == 0 {
                                    if let Some(cb) = &cb_exec {
                                        if let Err(e) = Python::attach(|py| cb.call1(py, (handle,)))
                                        {
                                            log::warn!("Profiler exec callback: {e}");
                                        }
                                    }
                                } else if let Some(cb) = &cb_tick {
                                    if let Err(e) =
                                        Python::attach(|py| cb.call1(py, (handle, elapsed)))
                                    {
                                        log::warn!("Profiler tick callback: {e}");
                                    }
                                }
                            },
                        )?;
                    }
                    Ok(())
                };
                let result = profile();
                let result = session.lock().unwrap().finish(result);
                if let Err(e) = result {
                    let message = e.to_string();
                    log::error!("Profiling failed: {message}");
                    *error.lock().unwrap() = Some(message.clone());
                    if let Some(cb) = cb_error {
                        if let Err(e) = Python::attach(|py| cb.call1(py, (message,))) {
                            log::warn!("Profiler error callback: {e}");
                        }
                    }
                }
                alive.store(false, Ordering::Release);
                if let Some(cb) = cb_done {
                    if let Err(e) = Python::attach(|py| cb.call0(py)) {
                        log::warn!("Profiler done callback: {e}");
                    }
                }
            })?;
        *proc_handle.worker.lock().unwrap() = Some(worker);
        Ok(proc_handle)
    }
}

type LogPath = Option<(File, PathBuf)>;

fn log_file(dir: &str, suffix: &str) -> PyResult<(File, PathBuf)> {
    let file = Builder::new()
        .prefix(".fapa")
        .suffix(suffix)
        .tempfile_in(Path::new(dir))?;
    Ok(file.keep().map_err(|e| e.error)?)
}

fn log_name(log: &LogPath) -> Option<String> {
    log.as_ref().map(|(_, path)| path.display().to_string())
}

fn redirect(log: &LogPath) -> std::io::Result<Stdio> {
    match log {
        Some((file, _)) => Ok(file.try_clone()?.into()),
        None => Ok(Stdio::null()),
    }
}

/// Terminable process handle returned to python after starting profiling
#[derive(Default, Debug, Clone)]
#[pyclass(module = "daemon", name = "ProcHandle", skip_from_py_object)]
struct ProcHandle {
    kill_flag: Arc<AtomicBool>,
    alive_flag: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
    worker: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
}

#[pymethods]
impl ProcHandle {
    #[getter]
    fn running(&self) -> bool {
        self.alive_flag.load(Ordering::Acquire)
    }

    #[getter]
    fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// Wait for the service and rules to be restored before exiting Python.
    fn wait(&self, py: Python<'_>) -> PyResult<()> {
        let worker = self.worker.lock().unwrap().take();
        if let Some(worker) = worker {
            if worker.thread().id() != thread::current().id() {
                py.detach(move || worker.join())
                    .map_err(|_| PyRuntimeError::new_err("Profiling worker failed"))?;
            }
        }
        if let Some(error) = self.error() {
            return Err(PyRuntimeError::new_err(error));
        }
        Ok(())
    }

    fn kill(&self) {
        self.kill_flag.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone)]
#[pyclass(module = "daemon", name = "ExecHandle", skip_from_py_object)]
struct ExecHandle {
    pid: u32,
    command: String,
    kill_flag: Arc<AtomicBool>,
    daemon_stdout_log: Option<String>,
    target_stdout_log: Option<String>,
    target_stderr_log: Option<String>,
}

impl ExecHandle {
    fn new(
        pid: u32,
        command: String,
        kill_flag: Arc<AtomicBool>,
        events_log: Option<String>,
        target_out: Option<String>,
        target_err: Option<String>,
    ) -> Self {
        ExecHandle {
            pid,
            command,
            kill_flag,
            daemon_stdout_log: events_log,
            target_stdout_log: target_out,
            target_stderr_log: target_err,
        }
    }
}

#[pymethods]
impl ExecHandle {
    #[getter]
    fn pid(&self) -> u32 {
        self.pid
    }

    #[getter]
    fn cmd(&self) -> &str {
        &self.command
    }

    #[getter]
    fn event_log(&self) -> Option<String> {
        self.daemon_stdout_log.clone()
    }

    #[getter]
    fn stdout_log(&self) -> Option<String> {
        self.target_stdout_log.clone()
    }

    #[getter]
    fn stderr_log(&self) -> Option<String> {
        self.target_stderr_log.clone()
    }

    fn kill(&self) {
        self.kill_flag.store(true, Ordering::Relaxed);
    }
}

impl PyProfiler {
    /// Creates a [Command] and configures it according to the [PyProfiler]
    /// Returns a tuple [CmdArgs] type to preserve the target command string
    fn build(&self, args: &str) -> PyResult<CmdArgs> {
        let opts = tokenize(args);
        let (target, opts) = opts
            .split_first()
            .ok_or_else(|| PyRuntimeError::new_err("Empty profiling command"))?;

        let mut cmd = Command::new(target);
        cmd.stdin(Stdio::null());

        if let Some(uid) = self.uid {
            cmd.uid(uid);
        }
        if let Some(gid) = self.gid {
            cmd.gid(gid);
        }
        if let Some(pwd) = self.pwd.as_ref() {
            cmd.current_dir(pwd);
        }
        if let Some(envs) = self.env.as_ref() {
            cmd.envs(envs);
        }

        cmd.args(opts);
        Ok((cmd, args.to_string()))
    }
}

/// Submit a validated update to the locally owned profiling session only.
#[pyfunction]
fn reload_profiler_rules(py: Python<'_>, system: &PySystem) -> PyResult<()> {
    let session = ACTIVE
        .lock()
        .unwrap()
        .upgrade()
        .ok_or_else(|| PyRuntimeError::new_err("No active profiling session"))?;
    let rules = system.rs.rules_db.clone();
    py.detach(move || session.lock().unwrap().reload(&rules))
        .map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

pub fn init_module(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyProfiler>()?;
    m.add_class::<ProcHandle>()?;
    m.add_class::<ExecHandle>()?;
    m.add_function(wrap_pyfunction!(reload_profiler_rules, m)?)?;

    Ok(())
}
