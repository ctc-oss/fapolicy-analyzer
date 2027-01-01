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

use std::rc::Rc;

use fapolicy_daemon::stats::{Rec, RecTs};

#[derive(Debug, Clone, Default)]
pub struct StatsState {
    pub running: bool,
    /// The latest report and the corresponding five-minute timelines.
    pub history: Option<Rc<(Rec, RecTs)>>,
    /// A watcher failure. Recoverable report errors travel in Rec.error.
    pub problem: Option<String>,
    /// Bumped per sample, for cheap change detection.
    pub samples: u64,
}

#[derive(Debug)]
pub enum StatsAction {
    Started,
    Sample(Rc<(Rec, RecTs)>),
    Failed(String),
    Stopped,
}

pub fn reduce(state: &mut StatsState, action: StatsAction) {
    match action {
        StatsAction::Started => state.running = true,
        StatsAction::Sample(sample) if state.running => {
            state.history = Some(sample);
            state.problem = None;
            state.samples += 1;
        }
        StatsAction::Sample(_) => {}
        StatsAction::Failed(problem) => {
            state.running = false;
            state.problem = Some(problem);
        }
        StatsAction::Stopped => state.running = false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_daemon::stats::Db;
    use std::time::{Duration, SystemTime};

    #[test]
    fn samples_clear_problems() {
        let mut state = StatsState::default();
        reduce(&mut state, StatsAction::Failed("missing".into()));
        assert_eq!(state.problem.as_deref(), Some("missing"));
        assert!(!state.running);
        reduce(&mut state, StatsAction::Started);
        let sample = Rc::new((Rec::default(), RecTs::default()));
        reduce(&mut state, StatsAction::Sample(sample.clone()));
        assert!(state.running);
        assert_eq!(state.problem, None);
        assert_eq!(state.samples, 1);
        assert!(Rc::ptr_eq(state.history.as_ref().unwrap(), &sample));

        reduce(&mut state, StatsAction::Failed("disconnected".into()));
        assert_eq!(state.problem.as_deref(), Some("disconnected"));
        assert!(Rc::ptr_eq(state.history.as_ref().unwrap(), &sample));
        reduce(&mut state, StatsAction::Started);
        reduce(&mut state, StatsAction::Stopped);
        reduce(&mut state, StatsAction::Sample(Rc::default()));
        assert_eq!(state.samples, 1);
        assert!(Rc::ptr_eq(state.history.as_ref().unwrap(), &sample));
    }

    #[test]
    fn history_keeps_five_minutes() {
        // The backend prunes relative to observation time. The store should
        // replace that snapshot, never append to or retime its two timelines.
        let mut state = StatsState::default();
        reduce(&mut state, StatsAction::Started);
        let mut db = Db::default();
        let start = SystemTime::UNIX_EPOCH;
        for t in 0..400 {
            let rec = Rec {
                object_hits: Some(t),
                ..Rec::default()
            };
            db.pruned_insert(
                start + Duration::from_secs(t),
                Duration::from_secs(300),
                rec.clone(),
            );
            if t == 0 || t == 399 {
                reduce(
                    &mut state,
                    StatsAction::Sample(Rc::new((rec, db.ts(Duration::MAX)))),
                );
            }
        }
        let (rec, ts) = state.history.as_deref().unwrap();
        assert_eq!(rec.object_hits, Some(399));
        assert_eq!(ts.timestamps.len(), 300);
        assert_eq!(ts.timestamps[0], 100.0);
        assert_eq!(ts.object_hits[0], Some(100));
        assert_eq!(ts.object_hits[299], Some(399));
    }
}
