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
//! `--count` (default 2) written by this run are kept. Normal exit cleans up
//! this run's files and prior candidates unless every restore attempt failed.

mod autosave;
pub mod format;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::gio;
use thiserror::Error;

use autosave::{Job, Writer};

pub use autosave::{timestamp, AutosaveFiles};

use crate::cli::Options;
use crate::operations::try_apply_locked;
use crate::store::{Changeset, Store, Subscription};

/// The preview must never offer or retire Python's default recovery files.
const AUTOSAVE_BASENAME: &str = "fapolicy-analyzer-gtk4.tmp";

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
    #[error("the changes in {} could not be applied: {reason}", path.display())]
    Apply { path: PathBuf, reason: String },
    #[error("session worker failed for {}", path.display())]
    Worker { path: PathBuf },
}

struct Inner {
    config: SessionConfig,
    /// A delayed restore must not import this run's own pending edits.
    previous: Vec<PathBuf>,
    restored: Cell<bool>,
    /// Only retire files that were superseded or safely recovered elsewhere.
    retire: RefCell<Vec<PathBuf>>,
    watch: RefCell<Option<(Subscription, Writer)>>,
}

/// Session file operations. Cheap to clone.
#[derive(Clone)]
pub struct SessionManager(Rc<Inner>);

impl SessionManager {
    pub fn new(config: SessionConfig) -> SessionManager {
        log::info!("session config: {config:?}");
        let files = AutosaveFiles::new(&config.autosave_basename);
        let previous = files.existing();
        SessionManager(Rc::new(Inner {
            config,
            retire: RefCell::new(previous.clone()),
            previous,
            restored: Cell::new(false),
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
        if self.0.watch.borrow().is_some() {
            return;
        }
        let writer = match Writer::new(&self.0.config) {
            Ok(writer) => writer,
            Err(error) => {
                log::warn!("could not start autosave writer: {error}");
                return;
            }
        };
        let sender = writer.send.clone();
        let last_revision = Cell::new(None);
        let watch = store.subscribe(move |state| {
            let previous = last_revision.replace(Some(state.revision));
            if previous.is_some_and(|last| last != state.revision)
                && sender.send(Job::Save(state.changesets.clone())).is_err()
            {
                log::warn!("autosave writer unavailable");
            }
        });
        self.0.watch.replace(Some((watch, writer)));
    }

    pub fn detect_previous_session(&self) -> bool {
        !self.0.previous.is_empty() && !self.0.restored.get()
    }

    /// Keep the same draft reservation through every fallback. A failed read
    /// or apply never publishes a partial queue or deletes the only backup.
    pub async fn restore_previous_session(&self, store: &Store) -> bool {
        let _reservation = store.mutation().await;
        if self.0.restored.get() {
            return true;
        }
        self.0.retire.borrow_mut().clear();
        for (index, path) in self.0.previous.iter().enumerate().rev() {
            match open_locked(path, store).await {
                Ok(()) => {
                    log::info!("restored session from {}", path.display());
                    self.0.restored.set(true);
                    let mut retire = self.0.previous[..=index].to_vec();
                    let skipped = self.0.previous[index + 1..].to_vec();
                    if !skipped.is_empty() {
                        let protected = gio::spawn_blocking(move || {
                            skipped
                                .into_iter()
                                .filter(|p| autosave::protect(p))
                                .collect::<Vec<_>>()
                        })
                        .await
                        .unwrap_or_default();
                        retire.extend(protected);
                        store.notify_user(
                            crate::i18n::tr("Restored an older session. Newer edits were preserved in the autosave directory."),
                            crate::store::NotificationKind::Warn,
                        );
                    }
                    self.0.retire.replace(retire.clone());
                    if let Some((_, writer)) = self.0.watch.borrow().as_ref() {
                        let _ = writer.send.send(Job::Retire(retire));
                    }
                    return true;
                }
                Err(e) => log::warn!("could not restore {e}"),
            }
        }
        false
    }

    /// Read and layer a saved session after earlier mutations have finished.
    pub async fn open_edit_session(&self, path: &Path, store: &Store) -> Result<(), SessionError> {
        let _reservation = store.mutation().await;
        open_locked(path, store).await
    }

    /// Take the snapshot inside the reservation so an overlapping Save cannot
    /// publish stale bytes after a more recent open or edit.
    pub async fn save_current(&self, store: &Store, path: &Path) -> Result<(), SessionError> {
        let _reservation = store.mutation().await;
        let changesets = store.state().changesets.clone();
        let target = path.to_owned();
        gio::spawn_blocking(move || write(&changesets, &target))
            .await
            .map_err(|_| SessionError::Worker {
                path: path.to_owned(),
            })?
    }

    /// Finish the serial writer before cleanup. A normal shutdown cannot leave
    /// behind files from a write that was still in flight.
    pub fn cleanup(&self) {
        if let Some((subscription, writer)) = self.0.watch.take() {
            drop(subscription);
            writer.shutdown();
        }
        autosave::remove_all(&self.0.retire.borrow());
    }
}

async fn open_locked(path: &Path, store: &Store) -> Result<(), SessionError> {
    let source = path.to_owned();
    let changesets = gio::spawn_blocking(move || read(&source))
        .await
        .map_err(|_| SessionError::Worker {
            path: path.to_owned(),
        })??;
    log::debug!("{} changesets in {}", changesets.len(), path.display());
    try_apply_locked(store, changesets)
        .await
        .map_err(|reason| SessionError::Apply {
            path: path.to_path_buf(),
            reason,
        })
}

fn write(changesets: &[Changeset], path: &Path) -> Result<(), SessionError> {
    log::info!(
        "saving {} changesets to {}",
        changesets.len(),
        path.display()
    );
    autosave::write_atomic(path, &format::to_json(changesets)).map_err(|source| SessionError::Io {
        path: path.to_path_buf(),
        source,
    })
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

    pub(super) fn rules_changeset() -> Changeset {
        let mut rules = RuleChanges::default();
        rules
            .set("[10-test.rules]\nallow perm=open all : all")
            .expect("rules");
        Changeset::Rules(rules)
    }

    #[test]
    fn autosave_keeps_newest_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let files = AutosaveFiles::new(dir.path().join("session"));
        let mut rotation = autosave::Rotation::default();
        let changes = [rules_changeset()];
        for _ in 0..4 {
            assert!(rotation.save(&files, 2, &changes));
        }
        assert_eq!(rotation.written.len(), 2);
        assert_eq!(rotation.written, files.existing());
    }

    #[test]
    fn empty_changesets_remove_this_runs_autosaves() {
        let dir = tempfile::tempdir().expect("tempdir");
        let files = AutosaveFiles::new(dir.path().join("session"));
        let startup = files.next_path();
        files.write(&startup, "[]").expect("startup");
        let mut rotation = autosave::Rotation::default();
        assert!(rotation.save(&files, 2, &[rules_changeset()]));
        assert!(rotation.save(&files, 2, &[]));
        assert_eq!(files.existing(), vec![startup]);
    }

    #[test]
    fn cleanup_removes_earlier_runs_too() {
        let dir = tempfile::tempdir().expect("tempdir");
        let files = AutosaveFiles::new(dir.path().join("session"));
        files.write(&files.next_path(), "[]").expect("prior save");
        let now = manager(dir.path(), 2);
        assert!(now.detect_previous_session());
        now.cleanup();
        assert!(files.existing().is_empty());
    }

    #[test]
    fn save_then_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("saved.json");
        write(&[rules_changeset()], &path).expect("save");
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

    fn loaded_store() -> Store {
        let store = Store::new();
        let state = crate::store::SystemState::empty(&Default::default());
        store.dispatch(crate::store::Action::SystemLoaded(state.into()));
        store
    }

    fn config_edit(text: &str) -> Changeset {
        let mut config = fapolicy_daemon::conf::ops::Changeset::default();
        config.set(text).expect("config");
        Changeset::DaemonConfig(config)
    }

    #[test]
    fn delayed_restore_layers_only_startup_candidates_and_quit_drains_writer() {
        gtk::glib::MainContext::new().block_on(async {
            let dir = tempfile::tempdir().expect("tempdir");
            let files = AutosaveFiles::new(dir.path().join("session"));
            let prior = dir.path().join("session_20260102_040000_000001.json");
            let corrupt = dir.path().join("session_20260102_040000_000002.json");
            write(&[rules_changeset()], &prior).expect("previous session");
            fs::write(&corrupt, "{").expect("corrupt save");
            let store = loaded_store();
            let session = manager(dir.path(), 2);
            session.watch(&store);
            let config = config_edit("permissive = 1\n");
            let incoming = dir.path().join("manual.json");
            write(std::slice::from_ref(&config), &incoming).expect("manual save");
            session
                .open_edit_session(&incoming, &store)
                .await
                .expect("open");
            assert!(session.restore_previous_session(&store).await);
            assert!(!session.detect_previous_session());
            // A second, already queued restore must not append the same edits.
            assert!(session.restore_previous_session(&store).await);
            assert_eq!(
                format::to_json(&store.state().changesets),
                format::to_json(&[config, rules_changeset()])
            );
            session.cleanup();
            assert!(files.existing().is_empty());
            assert!(incoming.is_file());
            assert_eq!(
                fs::read(
                    dir.path()
                        .join("unrestored-session_20260102_040000_000002.json")
                )
                .unwrap(),
                b"{"
            );
            assert_eq!(store.state().notifications.len(), 1);
            assert_eq!(
                store.state().notifications[0].kind,
                crate::store::NotificationKind::Warn
            );
        });
    }

    #[test]
    fn failed_replay_preserves_prior_draft_and_recovery_files() {
        gtk::glib::MainContext::new().block_on(async {
            let dir = tempfile::tempdir().expect("tempdir");
            let mut trust = crate::store::TrustChanges::new();
            trust.add(dir.path().join("missing").to_str().expect("test path"));
            let failed = dir.path().join("session_20260102_040000_000001.json");
            write(&[rules_changeset(), Changeset::Trust(trust)], &failed).expect("session");
            let original = fs::read(&failed).expect("read");
            let session = manager(dir.path(), 2);
            let store = loaded_store();
            session.watch(&store);
            let edit = config_edit("permissive = 0\n");
            let incoming = dir.path().join("draft.json");
            write(std::slice::from_ref(&edit), &incoming).expect("draft");
            session
                .open_edit_session(&incoming, &store)
                .await
                .expect("open");
            let revision = store.state().revision;
            assert!(!session.restore_previous_session(&store).await);
            assert_eq!(store.state().revision, revision);
            assert_eq!(
                format::to_json(&store.state().changesets),
                format::to_json(&[edit])
            );
            assert!(session.detect_previous_session());
            session.cleanup();
            assert_eq!(fs::read(failed).expect("recoverable"), original);
        });
    }

    #[test]
    fn save_takes_snapshot_after_pending_edits() {
        use std::future::Future;
        use std::task::{Context, Waker};
        gtk::glib::MainContext::new().block_on(async {
            let dir = tempfile::tempdir().expect("tempdir");
            let session = manager(dir.path(), 2);
            let store = loaded_store();
            let path = dir.path().join("saved.json");
            fs::write(&path, "old").expect("original");
            let reservation = store.mutation().await;
            let mut save = Box::pin(session.save_current(&store, &path));
            assert!(save
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending());
            assert_eq!(fs::read_to_string(&path).expect("old save"), "old");
            try_apply_locked(&store, vec![rules_changeset()])
                .await
                .unwrap();
            drop(reservation);
            save.await.expect("save completed");
            assert_eq!(
                fs::read_to_string(path).expect("latest bytes"),
                format::to_json(&[rules_changeset()])
            );
            assert!(session.save_current(&store, dir.path()).await.is_err());
            assert_eq!(store.state().changesets.len(), 1);
        });
    }

    #[test]
    fn preview_recovery_ignores_python_drafts_and_accepts_explicit_paths() {
        let dir = tempfile::tempdir().unwrap();
        let python = dir
            .path()
            .join("fapolicy-analyzer.tmp_20260101_000000_000000.json");
        fs::write(&python, "[]").unwrap();
        let options = <Options as clap::Parser>::parse_from(["preview", "--autosave"]);
        let config = SessionConfig::from_options(&options);
        let preview = dir
            .path()
            .join(config.autosave_basename.file_name().unwrap());
        assert!(AutosaveFiles::new(preview).existing().is_empty());
        let options = <Options as clap::Parser>::parse_from(["preview", "--session", "/tmp/site"]);
        assert_eq!(
            SessionConfig::from_options(&options).autosave_basename,
            Path::new("/tmp/site")
        );
    }

    #[test]
    fn count_defaults_to_two() {
        let options = <Options as clap::Parser>::parse_from(["fapolicy-analyzer", "-a"]);
        let config = SessionConfig::from_options(&options);
        assert!(config.autosave);
        assert_eq!(config.max_autosave_files, DEFAULT_AUTOSAVE_COUNT);
    }
}
