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

//! Application-owned profiling state. Only Exec publishes a capture. Failed
//! validation, startup cancellation and log collisions cannot expose old logs.

use crate::profiler::args::ProfilerForm;
use crate::profiler::run::LogPaths;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProfilerPhase {
    #[default]
    Idle,
    Starting,
    Running,
    Stopping,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedRun {
    pub display: String,
    pub form: ProfilerForm,
    pub logs: Option<LogPaths>,
    pub error: Option<String>,
    pub serial: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ProfilerState {
    pub phase: ProfilerPhase,
    pub form: ProfilerForm,
    pub display: Option<String>,
    pub pid: Option<u32>,
    pub elapsed: Option<u64>,
    pub stopping_ticks: u32,
    pub logs: Option<LogPaths>,
    pub finished: Option<FinishedRun>,
    pub reload_pending: bool,
    /// Keep increasing across Clear so a late output read is never reused.
    pub serial: u64,
}

impl ProfilerState {
    pub fn is_running(&self) -> bool {
        self.phase != ProfilerPhase::Idle
    }

    pub fn can_reload(&self) -> bool {
        self.phase == ProfilerPhase::Running && !self.reload_pending
    }

    pub fn analysis_log(&self) -> Option<&LogPaths> {
        self.finished.as_ref()?.logs.as_ref()
    }
}

#[derive(Debug)]
pub enum ProfilerAction {
    Started(ProfilerForm),
    Exec {
        pid: u32,
        display: String,
        logs: LogPaths,
    },
    Tick(u64),
    Reloading,
    Reloaded,
    Stopping,
    Done {
        error: Option<String>,
    },
    Cleared,
}

pub fn reduce(state: &mut ProfilerState, action: ProfilerAction) {
    match action {
        ProfilerAction::Started(form) if !state.is_running() => {
            *state = ProfilerState {
                phase: ProfilerPhase::Starting,
                form,
                serial: state.serial + 1,
                ..Default::default()
            };
        }
        ProfilerAction::Exec { pid, display, logs }
            if state.is_running() && state.pid.is_none() =>
        {
            state.display = Some(display);
            state.logs = Some(logs);
            state.pid = Some(pid);
            if state.phase == ProfilerPhase::Starting {
                state.phase = ProfilerPhase::Running;
            }
        }
        ProfilerAction::Tick(seconds) if state.is_running() => {
            state.elapsed = Some(seconds);
            if state.phase == ProfilerPhase::Stopping {
                state.stopping_ticks += 1;
            }
        }
        ProfilerAction::Reloading if state.can_reload() => state.reload_pending = true,
        ProfilerAction::Reloaded => state.reload_pending = false,
        ProfilerAction::Stopping if state.is_running() => state.phase = ProfilerPhase::Stopping,
        ProfilerAction::Done { error } if state.is_running() => {
            state.finished = Some(FinishedRun {
                display: state.display.take().unwrap_or_default(),
                form: state.form.clone(),
                logs: state.logs.take(),
                error,
                serial: state.serial,
            });
            state.phase = ProfilerPhase::Idle;
            state.pid = None;
            state.elapsed = None;
            state.reload_pending = false;
        }
        ProfilerAction::Cleared if !state.is_running() => {
            *state = ProfilerState {
                serial: state.serial,
                ..Default::default()
            };
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> ProfilerAction {
        ProfilerAction::Started(ProfilerForm {
            executable: "ls".into(),
            ..Default::default()
        })
    }

    fn exec() -> ProfilerAction {
        ProfilerAction::Exec {
            pid: 42,
            display: "ls -l".into(),
            logs: LogPaths {
                events: "events".into(),
                stdout: "stdout".into(),
                stderr: "stderr".into(),
            },
        }
    }

    #[test]
    fn run_lifecycle() {
        let mut state = ProfilerState::default();
        reduce(&mut state, start());
        assert!(!state.can_reload());
        reduce(&mut state, exec());
        assert!(state.can_reload());
        reduce(&mut state, ProfilerAction::Tick(1));
        reduce(&mut state, ProfilerAction::Reloading);
        assert!(!state.can_reload());
        reduce(&mut state, ProfilerAction::Reloaded);
        assert!(state.can_reload());
        reduce(&mut state, ProfilerAction::Stopping);
        reduce(&mut state, ProfilerAction::Tick(2));
        assert_eq!(state.stopping_ticks, 1);
        assert!(!state.can_reload());
        reduce(&mut state, ProfilerAction::Done { error: None });
        assert!(!state.is_running());
        assert!(state.analysis_log().is_some());
        assert_eq!(state.form.executable, "ls");
        assert_eq!(state.finished.as_ref().expect("finished").display, "ls -l");
        assert_eq!(state.serial, 1);
        reduce(&mut state, start());
        assert!(state.analysis_log().is_none());
        reduce(
            &mut state,
            ProfilerAction::Done {
                error: Some("activation failed".into()),
            },
        );
        assert!(state.analysis_log().is_none());
        assert_eq!(state.serial, 2);
        reduce(&mut state, ProfilerAction::Cleared);
        assert!(state.finished.is_none());
        assert!(state.form.is_empty());
        reduce(&mut state, start());
        assert_eq!(state.serial, 3);
    }

    #[test]
    fn stop_wins_over_exec_and_errors_preserve_real_captures() {
        let mut state = ProfilerState::default();
        reduce(&mut state, start());
        reduce(&mut state, ProfilerAction::Stopping);
        reduce(&mut state, exec());
        assert_eq!(state.phase, ProfilerPhase::Stopping);
        assert!(!state.can_reload());
        reduce(
            &mut state,
            ProfilerAction::Done {
                error: Some("restart failed".into()),
            },
        );
        assert!(state.analysis_log().is_some());
        reduce(&mut state, exec());
        assert_eq!(state.phase, ProfilerPhase::Idle);
        assert!(state.pid.is_none());
        assert_eq!(
            state.finished.as_ref().and_then(|r| r.error.as_deref()),
            Some("restart failed")
        );
    }
}
