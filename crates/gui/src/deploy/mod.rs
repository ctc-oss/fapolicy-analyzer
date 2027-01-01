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

//! Deploying pending changesets, replacing `operations/deploy_changesets_op.py`
//! and the deploy / checkpoint epics in `system_feature.py`.
//!
//! Flow: warn about unsaved page edits -> confirm (with the list of changes and
//! optional archive) -> automatic pre-deploy backup -> write configuration and
//! restart fapolicyd -> "Keep these changes?" with a 30 second countdown. Keeping
//! makes the deployed state the new checkpoint; anything else redeploys the
//! checkpoint and puts the changes back as pending.

pub mod backend;
pub mod dialogs;
pub mod summary;

use std::path::PathBuf;
use std::sync::Arc;

use gtk::gio;
use gtk::prelude::*;

use crate::operations::{finish_publication, Decision};
use crate::page::UnsavedChanges;
use crate::session::timestamp;
use crate::store::{Action, NotificationKind, Store, SystemState};
use crate::{dialogs as prompts, strings};

use dialogs::{ConfirmDeploymentDialog, REVERT_SECONDS};
use summary::DeploySummary;

/// Run the whole deploy flow for the pending changesets.
pub async fn deploy_changesets(
    parent: &impl IsA<gtk::Window>,
    store: &Store,
    unsaved: Option<UnsavedChanges>,
) {
    if let Some(kind) = unsaved {
        if !confirm_discard_unsaved(parent, kind).await {
            return;
        }
    }

    let _reservation = store.mutation().await;
    if !store.state().is_dirty() {
        return;
    }
    let (changesets, system, checkpoint) = {
        let state = store.state();
        match (state.system.clone(), state.checkpoint.clone()) {
            (Some(system), Some(checkpoint)) => (state.changesets.clone(), system, checkpoint),
            _ => {
                log::warn!("deploy requested before the system was loaded");
                return;
            }
        }
    };

    let summary = DeploySummary::new(&changesets, &system, &checkpoint);
    let Some(confirmed) = ConfirmDeploymentDialog::run(parent, &summary).await else {
        log::debug!("deploy cancelled");
        return;
    };

    if confirmed.save_state {
        if let Some(archive) = choose_archive(parent).await {
            if let Err(e) = save_archive(archive.clone()).await {
                // Deliberately stricter than Python, which deployed anyway: the user
                // asked for this backup, so don't change anything without it.
                log::error!("archive {} failed: {e}", archive.display());
                store.notify_user(strings::archive_error(), NotificationKind::Error);
                return;
            }
        }
    }

    let progress = store.notify_user(strings::deploying(), NotificationKind::Info);
    let deployed = run_deploy(Arc::clone(&system), true).await;
    if let Some(id) = progress {
        store.dispatch(Action::RemoveNotification(id));
    }
    if let Err(e) = deployed {
        log::error!("{}: {e}", strings::deploy_error());
        store.notify_user(strings::deploy_error(), NotificationKind::Error);
        return;
    }
    store.notify_user(strings::deploy_success(), NotificationKind::Success);

    if dialogs::keep_changes(parent, REVERT_SECONDS).await {
        finish_publication(store, Decision::Keep).await;
        return;
    }

    log::info!("reverting to the previous deployment");
    if let Err(e) = run_deploy(checkpoint, false).await {
        log::error!("revert failed: {e}");
        store.notify_user(strings::deploy_error(), NotificationKind::Error);
        return;
    }
    if finish_publication(store, Decision::Revert).await {
        store.notify_user(strings::revert_success(), NotificationKind::Success);
    }
}

async fn confirm_discard_unsaved(parent: &impl IsA<gtk::Window>, kind: UnsavedChanges) -> bool {
    let text = match kind {
        UnsavedChanges::Rules => strings::unsaved_rules_deploy_text(),
        UnsavedChanges::Config => strings::unsaved_config_deploy_text(),
    };
    prompts::confirm(
        parent,
        &strings::unsaved_dialog_title(),
        &text,
        &strings::cancel(),
        &strings::ok(),
    )
    .await
}

/// Deploy a state on a worker thread. `backup` takes the automatic pre-deploy
/// snapshot first (a failed backup is logged, not fatal, as in Python).
async fn run_deploy(state: Arc<SystemState>, backup: bool) -> Result<(), String> {
    let stamp = timestamp();
    gio::spawn_blocking(move || {
        if backup {
            match backend::snapshot(None, &stamp) {
                Ok(path) => log::info!("fapolicyd backup written to {}", path.display()),
                Err(e) => log::warn!("fapolicyd pre-deploy backup failed, continuing: {e}"),
            }
        }
        backend::deploy(&state).map_err(|e| e.to_string())?;
        // The inherited file writer can return success on an empty plan.
        // Never treat a stale checkpoint as a successful restoration.
        if !backup && fapolicy_app::sys::is_stale(&state) {
            return Err("Restoration could not be confirmed. Pending edits were kept.".into());
        }
        Ok(())
    })
    .await
    .unwrap_or_else(|_| Err("deploy worker panicked".to_string()))
}

async fn save_archive(path: PathBuf) -> Result<PathBuf, String> {
    let stamp = timestamp();
    gio::spawn_blocking(move || backend::snapshot(Some(&path), &stamp).map_err(|e| e.to_string()))
        .await
        .unwrap_or_else(|_| Err("archive worker panicked".to_string()))
}

/// Ask where to save the pre-deploy archive. `None` when cancelled, in which case
/// the deploy continues without it (as in Python).
async fn choose_archive(parent: &impl IsA<gtk::Window>) -> Option<PathBuf> {
    let archives = gtk::FileFilter::new();
    archives.set_name(Some(&strings::fa_archive_files_filter_label()));
    archives.add_pattern("*.tgz");
    let any = gtk::FileFilter::new();
    any.set_name(Some(&strings::any_files_filter_label()));
    any.add_pattern("*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&archives);
    filters.append(&any);

    let dialog = gtk::FileDialog::builder()
        .title(strings::save_as_file_label())
        .modal(true)
        .filters(&filters)
        .default_filter(&archives)
        .initial_name(format!("fapolicyd_{}.tgz", timestamp()))
        .build();
    match dialog.save_future(Some(parent)).await {
        Ok(file) => file.path(),
        Err(e) => {
            if !e.matches(gtk::DialogError::Dismissed) {
                log::warn!("archive dialog failed: {e}");
            }
            None
        }
    }
}
