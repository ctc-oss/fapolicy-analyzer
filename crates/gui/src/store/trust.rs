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

//! Trust check results, replacing `reducers/trust_reducer.py`.
//!
//! Each check run gets a generation number from the checker. Results tagged with
//! an older generation are dropped, which replaces the Python timestamp guard.

use std::rc::Rc;

use crate::trust::{TrustEntry, TrustKind};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CheckProgress {
    #[default]
    Idle,
    Running,
    Done,
    Failed(String),
}

/// Results of the latest check of one trust database.
#[derive(Debug, Clone, Default)]
pub struct TrustCheck {
    pub generation: u64,
    pub progress: CheckProgress,
    /// Entries expected in this run.
    pub total: usize,
    /// Entries checked so far, in completion order.
    pub entries: Vec<Rc<TrustEntry>>,
}

impl TrustCheck {
    pub fn is_running(&self) -> bool {
        self.progress == CheckProgress::Running
    }

    /// Percent complete while running; `None` otherwise.
    pub fn percent(&self) -> Option<u8> {
        if !self.is_running() {
            return None;
        }
        let pct = match self.total {
            0 => 100,
            total => self.entries.len().saturating_mul(100) / total,
        };
        Some(pct.min(100) as u8)
    }

    fn start(&mut self, generation: u64, total: usize) {
        self.generation = generation;
        self.progress = CheckProgress::Running;
        self.total = total;
        self.entries.clear();
    }
}

#[derive(Debug, Clone, Default)]
pub struct TrustChecks {
    pub system: TrustCheck,
    pub ancillary: TrustCheck,
}

impl TrustChecks {
    pub fn get(&self, kind: TrustKind) -> &TrustCheck {
        match kind {
            TrustKind::System => &self.system,
            TrustKind::Ancillary => &self.ancillary,
        }
    }

    fn get_mut(&mut self, kind: TrustKind) -> &mut TrustCheck {
        match kind {
            TrustKind::System => &mut self.system,
            TrustKind::Ancillary => &mut self.ancillary,
        }
    }
}

/// Trust check actions, wrapped by `Action::Trust`.
#[derive(Debug)]
pub enum TrustAction {
    Started {
        kind: TrustKind,
        generation: u64,
        total: usize,
    },
    Checked {
        kind: TrustKind,
        generation: u64,
        entries: Vec<TrustEntry>,
    },
    Finished {
        kind: TrustKind,
        generation: u64,
    },
    Failed {
        kind: TrustKind,
        generation: u64,
        error: String,
    },
}

pub(super) fn reduce(checks: &mut TrustChecks, action: TrustAction) {
    match action {
        TrustAction::Started {
            kind,
            generation,
            total,
        } => {
            let check = checks.get_mut(kind);
            if generation > check.generation {
                check.start(generation, total);
            }
        }
        TrustAction::Checked {
            kind,
            generation,
            entries,
        } => {
            let check = checks.get_mut(kind);
            if check.generation == generation && check.is_running() {
                check.entries.extend(entries.into_iter().map(Rc::new));
            }
        }
        TrustAction::Finished { kind, generation } => {
            let check = checks.get_mut(kind);
            if check.generation == generation && check.is_running() {
                check.progress = CheckProgress::Done;
            }
        }
        TrustAction::Failed {
            kind,
            generation,
            error,
        } => {
            let check = checks.get_mut(kind);
            if check.generation == generation && check.is_running() {
                check.progress = CheckProgress::Failed(error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust::TrustStatus;

    fn entry(path: &str) -> TrustEntry {
        TrustEntry {
            record: fapolicy_trust::db::Rec::without_source(fapolicy_trust::Trust::new(
                path, 0, "",
            )),
            status: TrustStatus::Unknown,
            destination: None,
        }
    }

    fn checked(generation: u64, paths: &[&str]) -> TrustAction {
        TrustAction::Checked {
            kind: TrustKind::System,
            generation,
            entries: paths.iter().map(|p| entry(p)).collect(),
        }
    }

    fn started(generation: u64, total: usize) -> TrustAction {
        TrustAction::Started {
            kind: TrustKind::System,
            generation,
            total,
        }
    }

    #[test]
    fn progress_through_a_run() {
        let mut checks = TrustChecks::default();
        reduce(&mut checks, started(1, 4));
        assert_eq!(checks.system.percent(), Some(0));

        reduce(&mut checks, checked(1, &["/a", "/b"]));
        assert_eq!(checks.system.percent(), Some(50));

        reduce(&mut checks, checked(1, &["/c", "/d"]));
        reduce(
            &mut checks,
            TrustAction::Finished {
                kind: TrustKind::System,
                generation: 1,
            },
        );
        assert_eq!(checks.system.progress, CheckProgress::Done);
        assert_eq!(checks.system.entries.len(), 4);
        assert_eq!(checks.system.percent(), None);
        reduce(
            &mut checks,
            TrustAction::Failed {
                kind: TrustKind::System,
                generation: 1,
                error: "late failure".into(),
            },
        );
        assert_eq!(checks.system.progress, CheckProgress::Done);
        // the other database is untouched
        assert_eq!(checks.ancillary.progress, CheckProgress::Idle);
    }

    #[test]
    fn stale_results_are_dropped() {
        let mut checks = TrustChecks::default();
        reduce(&mut checks, started(1, 10));
        reduce(&mut checks, checked(1, &["/old"]));
        reduce(&mut checks, started(2, 1));
        reduce(&mut checks, checked(1, &["/late-from-run-1"]));
        reduce(&mut checks, started(1, 10)); // an older start never wins
        assert_eq!(checks.system.generation, 2);
        assert!(checks.system.entries.is_empty());

        reduce(&mut checks, checked(2, &["/new"]));
        assert_eq!(checks.system.entries[0].path(), "/new");
    }

    #[test]
    fn empty_database_is_complete() {
        let mut checks = TrustChecks::default();
        reduce(&mut checks, started(1, 0));
        assert_eq!(checks.system.percent(), Some(100));
    }
}
