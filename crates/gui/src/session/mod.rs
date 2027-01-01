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

//! Edit sessions: save/open session files, autosave, and restore after a crash.
//! Replaces `session_manager.py`.
//!
//! Autosave semantics are the Python ones: with `--autosave`, every change to the
//! pending changesets writes a new timestamped file and only the newest
//! `--count` (default 2) written by this run are kept. On a normal exit every
//! autosave file is removed, so files only survive a crash, and the next start
//! offers to restore the newest one.

mod autosave;
pub mod format;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use thiserror::Error;

pub use autosave::{timestamp, AutosaveFiles};

use crate::cli::Options;
use crate::operations::apply_changesets;
use crate::store::{Changeset, Store, Subscription};

/// Default autosave file basename, under the application state/log dir.
const AUTOSAVE_BASENAME: &str = "fapolicy-analyzer.tmp";

/// Autosave files kept per run when `--count` is not given (`__iTmpFileCount`).
pub const DEFAULT_AUTOSAVE_COUNT: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    pub autosave: bool,
    /// Autosave files are written as `<basename>_<timestamp>.json`.
    pub autosave_basename: PathBuf,
    pub max_autosave_files: usize,
}

impl SessionConfig {
    pub fn from_options(options: &Options) -> SessionConfig {
        let autosave_basename = options
            .session
            .clone()
            .unwrap_or_else(|| Path::new(&fapolicy_app::cfg::log_dir()).join(AUTOSAVE_BASENAME));
        SessionConfig {
            autosave: options.autosave,
            autosave_basename,
            max_autosave_files: options.count.unwrap_or(DEFAULT_AUTOSAVE_COUNT).max(1),
        }
    }
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: {source}", path.display())]
    Format {
        path: PathBuf,
        source: format::FormatError,
    },
    #[error("the changes in {} could not be applied", path.display())]
    Apply { path: PathBuf },
}

struct Inner {
    config: SessionConfig,
    files: AutosaveFiles,
    /// Autosave files written by this run, oldest first.
    written: RefCell<Vec<PathBuf>>,
    watch: RefCell<Option<Subscription>>,
}

/// Session file operations. Cheap to clone.
#[derive(Clone)]
pub struct SessionManager(Rc<Inner>);

impl SessionManager {
    pub fn new(config: SessionConfig) -> SessionManager {
        log::info!("session config: {config:?}");
        let files = AutosaveFiles::new(&config.autosave_basename);
        SessionManager(Rc::new(Inner {
            config,
            files,
            written: RefCell::default(),
            watch: RefCell::default(),
        }))
    }

    pub fn config(&self) -> &SessionConfig {
        &self.0.config
    }

    /// Autosave whenever the pending changesets change (when enabled).
    pub fn watch(&self, store: &Store) {
        if !self.0.config.autosave {
            log::debug!("session autosave is disabled");
            return;
        }
        let weak = Rc::downgrade(&self.0);
        // `None` until the first (initial-state) callback, which is not a change.
        let last_len = std::cell::Cell::new(None);
        let watch = store.subscribe(move |state| {
            let len = state.changesets.len();
            if last_len.replace(Some(len)).is_none_or(|last| last == len) {
                return;
            }
            if let Some(inner) = weak.upgrade() {
                SessionManager(inner).autosave(&state.changesets);
            }
        });
        self.0.watch.replace(Some(watch));
    }

    /// Whether autosave files from a previous run exist.
    pub fn detect_previous_session(&self) -> bool {
        let found = self.0.files.existing();
        log::debug!("previous session files: {found:?}");
        !found.is_empty()
    }

    /// Re-apply the newest autosaved session that loads, newest first, then remove
    /// all autosave files. Returns whether one was restored.
    pub async fn restore_previous_session(&self, store: &Store) -> bool {
        let candidates = self.0.files.existing();
        let mut restored = false;
        for path in candidates.iter().rev() {
            match self.open_edit_session(path, store).await {
                Ok(()) => {
                    log::info!("restored session from {}", path.display());
                    restored = true;
                    break;
                }
                Err(e) => log::warn!("could not restore {e}"),
            }
        }
        // The restored changes were just autosaved again under a new name.
        autosave::remove_all(&candidates);
        restored
    }

    /// Load a session file and apply its changesets on top of the current state.
    pub async fn open_edit_session(&self, path: &Path, store: &Store) -> Result<(), SessionError> {
        let changesets = read(path)?;
        log::debug!("{} changesets in {}", changesets.len(), path.display());
        if apply_changesets(store, changesets).await {
            Ok(())
        } else {
            Err(SessionError::Apply {
                path: path.to_path_buf(),
            })
        }
    }

    /// Write the changesets to a session file.
    pub fn save_edit_session(
        &self,
        changesets: &[Changeset],
        path: &Path,
    ) -> Result<(), SessionError> {
        log::info!(
            "saving {} changesets to {}",
            changesets.len(),
            path.display()
        );
        fs::write(path, format::to_json(changesets)).map_err(|source| SessionError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Write a new autosave file and drop the oldest beyond the configured count.
    /// With nothing pending (after a deploy), this run's autosaves are removed.
    pub fn autosave(&self, changesets: &[Changeset]) {
        let inner = &self.0;
        if changesets.is_empty() {
            autosave::remove_all(&inner.written.take());
            return;
        }

        let path = inner.files.next_path();
        if let Err(e) = inner.files.write(&path, &format::to_json(changesets)) {
            // same as Python: warn and carry on editing
            log::warn!("autosave to {} failed: {e}", path.display());
            return;
        }
        log::debug!("autosaved to {}", path.display());

        let mut written = inner.written.borrow_mut();
        written.push(path);
        let excess = written
            .len()
            .saturating_sub(inner.config.max_autosave_files);
        let removed: Vec<PathBuf> = written.drain(..excess).collect();
        autosave::remove_all(&removed);
    }

    /// Remove every autosave file (this run's and any left from earlier runs).
    /// Called on a normal exit (`SessionManager.cleanup` via atexit in Python).
    pub fn cleanup(&self) {
        let inner = &self.0;
        inner.watch.take();
        let mut files = inner.files.existing();
        files.extend(inner.written.take());
        files.sort();
        files.dedup();
        log::info!("removing {} autosave files", files.len());
        autosave::remove_all(&files);
    }
}

fn read(path: &Path) -> Result<Vec<Changeset>, SessionError> {
    let text = fs::read_to_string(path).map_err(|source| SessionError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    format::from_json(&text).map_err(|source| SessionError::Format {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use fapolicy_rules::ops::Changeset as RuleChanges;

    use super::*;

    fn manager(dir: &Path, count: usize) -> SessionManager {
        SessionManager::new(SessionConfig {
            autosave: true,
            autosave_basename: dir.join("session"),
            max_autosave_files: count,
        })
    }

    fn rules_changeset() -> Changeset {
        let mut rules = RuleChanges::default();
        rules
            .set("[10-test.rules]\nallow perm=open all : all")
            .expect("rules");
        Changeset::Rules(rules)
    }

    #[test]
    fn autosave_keeps_newest_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let session = manager(dir.path(), 2);
        let changes = vec![rules_changeset()];
        for _ in 0..4 {
            session.autosave(&changes);
        }
        let files = session.0.files.existing();
        assert_eq!(files.len(), 2);
        assert_eq!(*session.0.written.borrow(), files);
        assert!(session.detect_previous_session());
    }

    #[test]
    fn empty_changesets_remove_this_runs_autosaves() {
        let dir = tempfile::tempdir().expect("tempdir");
        let session = manager(dir.path(), 2);
        session.autosave(&[rules_changeset()]);
        session.autosave(&[]);
        assert!(!session.detect_previous_session());
    }

    #[test]
    fn cleanup_removes_earlier_runs_too() {
        let dir = tempfile::tempdir().expect("tempdir");
        let earlier = manager(dir.path(), 2);
        earlier.autosave(&[rules_changeset()]);

        let now = manager(dir.path(), 2);
        assert!(now.detect_previous_session());
        now.cleanup();
        assert!(!now.detect_previous_session());
    }

    #[test]
    fn save_then_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let session = manager(dir.path(), 2);
        let path = dir.path().join("saved.json");
        session
            .save_edit_session(&[rules_changeset()], &path)
            .expect("save");
        let changesets = read(&path).expect("read");
        assert!(matches!(changesets.as_slice(), [Changeset::Rules(_)]));
    }

    #[test]
    fn read_reports_bad_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("bad.json");
        fs::write(&path, "{").expect("write");
        assert!(matches!(read(&path), Err(SessionError::Format { .. })));
        assert!(matches!(
            read(&dir.path().join("missing.json")),
            Err(SessionError::Io { .. })
        ));
    }

    #[test]
    fn count_defaults_to_two() {
        let options = <Options as clap::Parser>::parse_from(["fapolicy-analyzer", "-a"]);
        let config = SessionConfig::from_options(&options);
        assert!(config.autosave);
        assert_eq!(config.max_autosave_files, DEFAULT_AUTOSAVE_COUNT);
    }
}
