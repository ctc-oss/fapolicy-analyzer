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

//! Long-running operations started from the main window.

use std::path::Path;
use std::sync::Arc;

use gtk::gio;

use crate::i18n::tr;
use crate::store::{Action, Changeset, Draft, NotificationKind, Store, SystemState};

/// Wait for all requests ahead of this one without keeping a store borrow.
pub(crate) async fn idle(store: &Store) {
    drop(store.mutation().await);
}

/// Take the base snapshot *after* earlier operations have completed.
pub async fn apply_changesets(store: &Store, changesets: Vec<Changeset>) -> bool {
    let _reservation = store.mutation().await;
    apply_locked(store, changesets).await
}

pub(crate) async fn apply_locked(store: &Store, changesets: Vec<Changeset>) -> bool {
    if let Err(error) = try_apply_locked(store, changesets).await {
        log::error!("applying changes failed: {error}");
        store.notify_user(
            format!("{}\n{error}", tr("Error applying changes")),
            NotificationKind::Error,
        );
        return false;
    }
    true
}

/// Session recovery must be able to try an older candidate before notifying
/// the user. Report the error to the caller and keep the store unchanged.
pub(crate) async fn try_apply_locked(
    store: &Store,
    changesets: Vec<Changeset>,
) -> Result<(), String> {
    debug_assert!(store.mutating());
    if changesets.is_empty() {
        return Ok(());
    }
    let (revision, base) = {
        let state = store.state();
        (state.revision, state.system.clone())
    };
    let base = base.ok_or_else(|| "no system loaded".to_owned())?;
    let (candidate, changesets) = gio::spawn_blocking(move || {
        draft(&base, &changesets).map(|candidate| (Draft::new(candidate), changesets))
    })
    .await
    .map_err(|_| "apply worker panicked".to_owned())??;
    if store.state().revision != revision {
        return Err("the draft changed during replay".into());
    }
    store.dispatch(Action::ChangesetsApplied {
        revision,
        changesets,
        draft: candidate,
    });
    Ok(())
}

fn current(store: &Store, revision: u64) -> bool {
    if store.state().revision == revision {
        return true;
    }
    log::warn!("discarding a stale draft result for revision {revision}");
    store.notify_user(tr("Error applying changes"), NotificationKind::Error);
    false
}

/// Construct the whole replacement before publishing any part of a batch.
fn draft(base: &SystemState, edits: &[Changeset]) -> Result<SystemState, String> {
    let Some((first, rest)) = edits.split_first() else {
        return Ok(base.clone());
    };
    rest.iter()
        .try_fold(first.apply_to(base)?, |current, edit| {
            edit.apply_to(&current)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    Keep,
    Revert,
}

/// Read the daemon's publication into a copy of the selected state. The file
/// transaction has already finished. A read failure cannot reverse it.
fn refreshed(
    target: Arc<SystemState>,
    previous: &SystemState,
    refresh: impl FnOnce(&mut SystemState, &SystemState) -> Result<bool, String>,
) -> (Arc<SystemState>, Option<String>) {
    let mut next = (*target).clone();
    match refresh(&mut next, previous) {
        Ok(true) => (Arc::new(next), None),
        Ok(false) => (Arc::new(next), Some(tr(
            "The published database does not yet confirm the file changes. System Trust shows the last available publication.",
        ))),
        Err(error) => (target, Some(refresh_error(&error))),
    }
}

fn refresh_error(error: &str) -> String {
    tr("Could not refresh System Trust. Showing the previous snapshot. {error}")
        .replace("{error}", error)
}

fn read_publication(target: &mut SystemState, previous: &SystemState) -> Result<bool, String> {
    fapolicy_trust::load::refresh_published(
        Path::new(&target.config.system.trust_lmdb_path),
        &mut target.trust_db,
        &previous.trust_db,
    )
    .map_err(|e| e.to_string())
}

/// Caller holds the mutation reservation across the whole deployment dialog.
/// A Revert refreshes the old checkpoint relative to the just-written draft.
/// The old queue and both snapshots remain recoverable until replay succeeds.
pub(crate) async fn finish_publication(store: &Store, decision: Decision) -> bool {
    finish_with(store, decision, read_publication).await
}

async fn finish_with(
    store: &Store,
    decision: Decision,
    refresh: impl FnOnce(&mut SystemState, &SystemState) -> Result<bool, String> + Send + 'static,
) -> bool {
    debug_assert!(store.mutating());
    let (revision, target, previous, pending) = {
        let state = store.state();
        let (Some(system), Some(checkpoint)) = (&state.system, &state.checkpoint) else {
            return false;
        };
        match decision {
            Decision::Keep => (state.revision, system.clone(), checkpoint.clone(), None),
            Decision::Revert => (
                state.revision,
                checkpoint.clone(),
                system.clone(),
                Some(state.changesets.clone()),
            ),
        }
    };
    let fallback = target.clone();
    let (checkpoint, warning) = gio::spawn_blocking(move || refreshed(target, &previous, refresh))
        .await
        .unwrap_or_else(|_| (fallback, Some(refresh_error("refresh worker panicked"))));
    if !current(store, revision) {
        return false;
    }
    if let Some(warning) = warning {
        log::warn!("{warning}");
        store.notify_user(warning, NotificationKind::Warn);
    } else {
        log::info!("System Trust refresh confirmed after {decision:?}");
    }
    let replay = if let Some(edits) = pending {
        let base = checkpoint.clone();
        let result = gio::spawn_blocking(move || draft(&base, &edits).map(Draft::new))
            .await
            .unwrap_or_else(|_| Err("replay worker panicked".to_owned()));
        match result {
            Ok(candidate) => Some(candidate),
            Err(error) => {
                let message = tr("The previous files were restored, but the pending edits could not be reapplied. Save your edits separately and reload the system. {error}")
                    .replace("{error}", &error);
                log::error!("{message}");
                store.notify_user(message, NotificationKind::Error);
                return false;
            }
        }
    } else {
        None
    };
    if !current(store, revision) {
        return false;
    }
    store.dispatch(Action::Publication {
        revision,
        checkpoint,
        replay,
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::TrustChanges;
    use fapolicy_trust::source::TrustSource;
    use gtk::glib;
    use std::cell::RefCell;
    use std::future::Future;
    use std::rc::Rc;
    use std::task::{Context, Waker};

    fn loaded() -> Store {
        let store = Store::new();
        store.dispatch(Action::SystemLoaded(
            SystemState::empty(&Default::default()).into(),
        ));
        store
    }

    fn config(text: &str) -> Changeset {
        let mut edit = fapolicy_daemon::conf::ops::Changeset::default();
        edit.set(text).unwrap();
        Changeset::DaemonConfig(edit)
    }

    fn add(path: &str) -> Changeset {
        let mut edit = TrustChanges::new();
        edit.add(path);
        Changeset::Trust(edit)
    }

    #[test]
    fn ordered_trust_edits_preserve_primary_and_fragment_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test file");
        std::fs::write(&path, b"test").unwrap();
        let path = path.to_str().unwrap();
        let mut cfg = fapolicy_app::cfg::All::default();
        cfg.system.trust_dir_path = dir.path().to_str().unwrap().into();
        let base = SystemState::empty(&cfg);
        let mut edit = TrustChanges::new();
        edit.add_to(path, "");
        edit.add_to(path, "site.trust");
        let both = Changeset::Trust(edit).apply_to(&base).unwrap();
        assert_eq!(both.trust_db.editable_for(path).len(), 2);
        let mut ambiguous = TrustChanges::new();
        ambiguous.del(path);
        assert!(Changeset::Trust(ambiguous).apply_to(&both).is_err());

        let mut edit = TrustChanges::new();
        edit.del_from(path, "site.trust");
        edit.del_from(path, "");
        edit.add_to(path, "site.trust");
        let next = Changeset::Trust(edit).apply_to(&both).unwrap();
        assert_eq!(next.trust_db.editable_for(path).len(), 1);
        let fragment = dir.path().join("site.trust");
        let source = TrustSource::DFile(fragment.to_str().unwrap().into());
        assert!(next.trust_db.get_source(path, &source).is_some());
        assert!(next.trust_db.active().is_empty());
        assert!(!fragment.exists());
        assert!(base.trust_db.editable_for(path).is_empty());
    }

    #[test]
    fn overlapping_saves_take_the_latest_base_in_request_order() {
        glib::MainContext::new().block_on(async {
            let store = loaded();
            let file = tempfile::NamedTempFile::new().unwrap();
            let path = file.path().to_str().unwrap();
            let guard = store.mutation().await;
            let mut first = Box::pin(apply_changesets(&store, vec![add(path)]));
            let mut second = Box::pin(apply_changesets(&store, vec![config("permissive=1")]));
            let mut barrier = Box::pin(idle(&store));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(first.as_mut().poll(&mut cx).is_pending());
            assert!(second.as_mut().poll(&mut cx).is_pending());
            assert!(barrier.as_mut().poll(&mut cx).is_pending());
            drop(guard);
            assert!(second.as_mut().poll(&mut cx).is_pending());
            assert!(first.await);
            assert!(barrier.as_mut().poll(&mut cx).is_pending());
            assert!(second.await);
            barrier.await;
            let state = store.state();
            assert_eq!(state.revision, 3);
            assert!(matches!(
                state.changesets.as_slice(),
                [Changeset::Trust(_), Changeset::DaemonConfig(_)]
            ));
            let draft = state.system.as_ref().unwrap();
            assert_eq!(draft.trust_db.editable_for(path).len(), 1);
            assert_eq!(draft.daemon_config.text(), "permissive=1");
            assert!(state
                .checkpoint
                .as_ref()
                .unwrap()
                .trust_db
                .editable_for(path)
                .is_empty());
        });
    }

    #[test]
    fn failed_batch_and_failed_replay_keep_the_complete_recoverable_draft() {
        glib::MainContext::new().block_on(async {
            let store = loaded();
            let file = tempfile::NamedTempFile::new().unwrap();
            let path = file.path().to_str().unwrap().to_owned();
            assert!(apply_changesets(&store, vec![config("permissive=1"), add(&path)]).await);
            let saved = store.state().system.clone().unwrap();
            let checkpoint = store.state().checkpoint.clone().unwrap();
            let edits = crate::session::format::to_json(&store.state().changesets);
            drop(file);
            assert!(!apply_changesets(&store, vec![config("permissive=0"), add(&path)]).await);
            let _guard = store.mutation().await;
            assert!(!finish_with(&store, Decision::Revert, |_, _| Ok(true)).await);
            let state = store.state();
            assert_eq!(state.revision, 2);
            assert!(Arc::ptr_eq(&saved, state.system.as_ref().unwrap()));
            assert!(Arc::ptr_eq(&checkpoint, state.checkpoint.as_ref().unwrap()));
            assert_eq!(crate::session::format::to_json(&state.changesets), edits);
            assert_eq!(
                state.notifications.back().unwrap().kind,
                NotificationKind::Error
            );
        });
    }

    #[test]
    fn revert_refreshes_previous_base_then_publishes_replay_atomically() {
        glib::MainContext::new().block_on(async {
            let store = loaded();
            assert!(apply_changesets(&store, vec![config("permissive=1")]).await);
            let seen = Rc::new(RefCell::new(Vec::new()));
            let snapshots = seen.clone();
            let _sub = store.subscribe(move |state| {
                snapshots
                    .borrow_mut()
                    .push((state.revision, state.changesets.len()));
            });
            let _guard = store.mutation().await;
            assert!(
                finish_with(&store, Decision::Revert, |target, previous| {
                    assert_eq!(previous.daemon_config.text(), "permissive=1");
                    assert_ne!(target.daemon_config.text(), "permissive=1");
                    Ok(true)
                })
                .await
            );
            assert_eq!(*seen.borrow(), vec![(2, 1), (3, 1)]);
            let state = store.state();
            let draft = state.system.as_ref().unwrap();
            assert_eq!(draft.daemon_config.text(), "permissive=1");
            assert_ne!(
                state.checkpoint.as_ref().unwrap().daemon_config.text(),
                draft.daemon_config.text()
            );
        });
    }

    #[test]
    fn kept_write_survives_unconfirmed_or_unavailable_publication() {
        for result in [Ok(false), Err("offline".to_string())] {
            glib::MainContext::new().block_on(async {
                let store = loaded();
                assert!(apply_changesets(&store, vec![config("permissive=1")]).await);
                let _guard = store.mutation().await;
                let failed = result.is_err();
                let old = store.state().system.clone().unwrap();
                assert!(
                    finish_with(&store, Decision::Keep, move |target, previous| {
                        assert_eq!(target.daemon_config.text(), "permissive=1");
                        assert_ne!(previous.daemon_config.text(), "permissive=1");
                        result
                    })
                    .await
                );
                let state = store.state();
                assert!(!state.is_dirty());
                assert_eq!(state.notifications.len(), 1);
                let warning = state.notifications.back().unwrap();
                assert_eq!(warning.kind, NotificationKind::Warn);
                assert_eq!(warning.text.contains("offline"), failed);
                let kept = state.system.as_ref().unwrap();
                assert_eq!(Arc::ptr_eq(&old, kept), failed);
                assert!(Arc::ptr_eq(kept, state.checkpoint.as_ref().unwrap()));
            });
        }
    }
}
