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

//! Profiling session state, replacing `profiler_reducer.py`. It lives in the store
//! so a run keeps going (and is shown again) when the user leaves the page, and
//! so the rules page knows when "Apply to Profiler" makes sense.

use crate::profiler::args::ProfilerForm;
use crate::profiler::run::LogPaths;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProfilerPhase {
    #[default]
    Idle,
    /// fapolicyd is being swapped for the profiling instance.
    Starting,
    Running,
    /// Stop was pressed; waiting for the target and fapolicyd.
    Stopping,
}

/// A finished run, kept for the output pane and Analyze.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedRun {
    pub display: String,
    pub form: ProfilerForm,
    pub logs: Option<LogPaths>,
    /// The target ran under the profiling daemon (its events can be analyzed).
    pub succeeded: bool,
    /// Bumped per run so the page reloads the output once.
    pub serial: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ProfilerState {
    pub phase: ProfilerPhase,
    /// The form of the last started run (restored when the page reopens).
    pub form: ProfilerForm,
    /// Command line of the current run.
    pub display: Option<String>,
    pub pid: Option<u32>,
    pub elapsed: Option<u64>,
    /// Ticks since Stop was pressed (the Python page appended a dot per tick).
    pub stopping_ticks: u32,
    pub logs: Option<LogPaths>,
    pub finished: Option<FinishedRun>,
}

impl ProfilerState {
    pub fn is_running(&self) -> bool {
        self.phase != ProfilerPhase::Idle
    }

    /// Events log of the last finished run, for Analyze.
    pub fn analysis_log(&self) -> Option<&LogPaths> {
        self.finished
            .as_ref()
            .filter(|f| f.succeeded)
            .and_then(|f| f.logs.as_ref())
    }
}

/// What a started run reports to the store.
#[derive(Debug)]
pub struct RunStart {
    pub display: String,
    pub form: ProfilerForm,
    pub logs: LogPaths,
}

#[derive(Debug)]
pub enum ProfilerAction {
    Started(Box<RunStart>),
    Exec(u32),
    Tick(u64),
    Stopping,
    Done {
        succeeded: bool,
    },
    /// Clear Fields.
    Cleared,
}

pub fn reduce(state: &mut ProfilerState, action: ProfilerAction) {
    match action {
        ProfilerAction::Started(start) => {
            let RunStart {
                display,
                form,
                logs,
            } = *start;
            state.phase = ProfilerPhase::Starting;
            state.form = form;
            state.display = Some(display);
            state.pid = None;
            state.elapsed = None;
            state.stopping_ticks = 0;
            state.logs = Some(logs);
        }
        ProfilerAction::Exec(pid) => {
            state.pid = Some(pid);
            if state.phase == ProfilerPhase::Starting {
                state.phase = ProfilerPhase::Running;
            }
        }
        ProfilerAction::Tick(seconds) => {
            state.elapsed = Some(seconds);
            if state.phase == ProfilerPhase::Stopping {
                state.stopping_ticks += 1;
            }
        }
        ProfilerAction::Stopping => {
            if state.is_running() {
                state.phase = ProfilerPhase::Stopping;
            }
        }
        ProfilerAction::Done { succeeded } => {
            let serial = state.finished.as_ref().map_or(1, |f| f.serial + 1);
            state.finished = Some(FinishedRun {
                display: state.display.take().unwrap_or_default(),
                form: state.form.clone(),
                logs: state.logs.take(),
                succeeded,
                serial,
            });
            state.phase = ProfilerPhase::Idle;
            state.pid = None;
            state.elapsed = None;
        }
        ProfilerAction::Cleared => {
            if !state.is_running() {
                *state = ProfilerState {
                    finished: None,
                    ..ProfilerState::default()
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn run_lifecycle() {
        let mut state = ProfilerState::default();
        let logs = LogPaths::in_dir(Path::new("/var/tmp"), 1);
        reduce(
            &mut state,
            ProfilerAction::Started(Box::new(RunStart {
                display: "ls -l".into(),
                form: ProfilerForm {
                    executable: "ls".into(),
                    ..Default::default()
                },
                logs: logs.clone(),
            })),
        );
        assert!(state.is_running());
        reduce(&mut state, ProfilerAction::Exec(42));
        assert_eq!(state.phase, ProfilerPhase::Running);
        reduce(&mut state, ProfilerAction::Tick(1));
        reduce(&mut state, ProfilerAction::Stopping);
        reduce(&mut state, ProfilerAction::Tick(2));
        assert_eq!(state.stopping_ticks, 1);
        reduce(&mut state, ProfilerAction::Done { succeeded: true });
        assert!(!state.is_running());
        assert_eq!(state.analysis_log(), Some(&logs));
        assert_eq!(state.form.executable, "ls");
        let finished = state.finished.clone().expect("finished");
        assert_eq!(finished.display, "ls -l");
        assert_eq!(finished.serial, 1);
        // a failed run keeps its logs for display but cannot be analyzed
        reduce(
            &mut state,
            ProfilerAction::Started(Box::new(RunStart {
                display: "x".into(),
                form: ProfilerForm::default(),
                logs: logs.clone(),
            })),
        );
        reduce(&mut state, ProfilerAction::Done { succeeded: false });
        assert_eq!(state.analysis_log(), None);
        assert_eq!(state.finished.as_ref().map(|f| f.serial), Some(2));
        reduce(&mut state, ProfilerAction::Cleared);
        assert!(state.finished.is_none());
        assert!(state.form.is_empty());
    }
}
