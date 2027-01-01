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

//! Cache statistics state, replacing `stats_reducer.py`.

use fapolicy_daemon::stats::Rec;

use crate::stats::History;

#[derive(Debug, Clone, Default)]
pub struct StatsState {
    /// The state file watcher has been started.
    pub running: bool,
    pub history: History,
    /// Why the state file could not be read, until the next good sample.
    pub problem: Option<String>,
    /// Bumped per sample, for cheap change detection.
    pub samples: u64,
}

#[derive(Debug)]
pub enum StatsAction {
    Started,
    /// A new report, taken at `at` (seconds since the epoch).
    Sample {
        at: i64,
        rec: Box<Rec>,
    },
    Unreadable(String),
}

pub fn reduce(state: &mut StatsState, action: StatsAction) {
    match action {
        StatsAction::Started => state.running = true,
        StatsAction::Sample { at, rec } => {
            state.history.push(at, *rec);
            state.problem = None;
            state.samples += 1;
        }
        StatsAction::Unreadable(problem) => state.problem = Some(problem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_clear_problems() {
        let mut state = StatsState::default();
        reduce(&mut state, StatsAction::Started);
        reduce(&mut state, StatsAction::Unreadable("missing".into()));
        assert_eq!(state.problem.as_deref(), Some("missing"));
        reduce(
            &mut state,
            StatsAction::Sample {
                at: 1,
                rec: Box::default(),
            },
        );
        assert!(state.running);
        assert_eq!(state.problem, None);
        assert_eq!(state.samples, 1);
        assert_eq!(state.history.len(), 1);
    }
}
