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

//! Preview and deploy the current draft. A single writer reservation spans
//! planning through Keep or rollback, including the published trust refresh.

pub mod backend;
mod backup;
pub mod dialogs;
pub mod summary;

use std::path::PathBuf;

use gtk::gio;
use gtk::prelude::*;

use crate::i18n::tr;
use crate::operations::{finish_publication, Decision};
use crate::page::UnsavedChanges;
use crate::session::timestamp;
use crate::store::{Action, NotificationKind, PolicyCheck, Store};
use crate::{dialogs as prompts, strings};

use backend::{DeployError, Plan};
use dialogs::{ConfirmDeploymentDialog, REVERT_SECONDS};

/// The main loop never waits on file access, the journal mutex or D-Bus.
async fn worker<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, DeployError> + Send + 'static,
) -> Result<T, DeployError> {
    gio::spawn_blocking(job)
        .await
        .unwrap_or(Err(DeployError::Worker))
}

pub async fn deploy_changesets(
    parent: &impl IsA<gtk::Window>,
    store: &Store,
    unsaved: Option<UnsavedChanges>,
) {
    if let Some(kind) = unsaved {
        if !confirm_unsaved(parent, kind).await {
            return;
        }
    }

    let _reservation = store.mutation().await;
    if !store.state().can_deploy() {
        return;
    }
    let (edits, draft, checkpoint) = {
        let state = store.state();
        let (Some(draft), Some(checkpoint)) = (&state.system, &state.checkpoint) else {
            return;
        };
        (state.changesets.clone(), draft.clone(), checkpoint.clone())
    };
    let preview = worker(move || {
        let Some(plan) = Plan::prepare(draft, checkpoint)? else {
            return Ok(None);
        };
        let summary = plan.summary(&edits);
        Ok(Some((plan, summary)))
    })
    .await;
    let (plan, summary) = match preview {
        Ok(Some(preview)) => preview,
        Ok(None) => {
            store.notify_user(
                tr("There are no changes to deploy."),
                NotificationKind::Info,
            );
            return;
        }
        Err(error) => return failed(store, error, false),
    };
    let Some(confirmed) = ConfirmDeploymentDialog::run(parent, &summary).await else {
        log::debug!("deploy cancelled");
        return;
    };
    let archive = if confirmed.save_state {
        match choose_archive(parent).await {
            Ok(Some(path)) => Some(path),
            Ok(None) => return,
            Err(error) => return failed(store, error, false),
        }
    } else {
        None
    };
    let progress = store.notify_user(strings::deploying(), NotificationKind::Info);
    let stamp = timestamp();
    let deployed = worker(move || plan.publish(archive.as_deref(), &stamp)).await;
    if let Some(id) = progress {
        store.dispatch(Action::RemoveNotification(id));
    }
    let published = match deployed {
        Ok(published) => published,
        Err(error) => return failed(store, error, false),
    };

    let (decision, warning) = if dialogs::keep_changes(parent, REVERT_SECONDS).await {
        (Decision::Keep, published.warning)
    } else {
        log::info!("reverting to the previous deployment");
        match worker(move || published.revert()).await {
            Ok(warning) => (Decision::Revert, warning),
            Err(error) => return failed(store, error, true),
        }
    };
    if !finish_publication(store, decision).await {
        store.dispatch(Action::RecoveryRequired);
        return;
    }
    let message = match decision {
        Decision::Keep => {
            log::info!("Deployment kept");
            strings::deploy_success()
        }
        Decision::Revert => {
            log::info!("Deployment reverted");
            strings::revert_success()
        }
    };
    if let Some(warning) = warning {
        log::warn!("{message} {warning}");
        store.notify_user(format!("{message}\n{warning}"), NotificationKind::Warn);
    } else {
        store.notify_user(message, NotificationKind::Success);
    }
}

fn failure_message(error: &DeployError, reverting: bool) -> String {
    let text = error.to_string();
    let detail = text.strip_prefix("Deployment failed: ").unwrap_or(&text);
    if reverting {
        strings::revert_error(detail)
    } else if matches!(error, DeployError::Archive(_)) {
        format!("{}\n{detail}", strings::archive_error())
    } else {
        strings::deploy_error(detail)
    }
}

fn failed(store: &Store, error: DeployError, reverting: bool) {
    let mut message = failure_message(&error, reverting);
    // A failed recovery can leave a new journal with the old checkpoint.
    // Do not allow a later edit to silently rebase that inconsistent pair.
    let recovery = reverting
        || matches!(
            error,
            DeployError::Transaction(fapolicy_app::sys::Error::Recovery(_, _))
                | DeployError::Worker
        );
    let check = if recovery {
        store.dispatch(Action::RecoveryRequired);
        message.push('\n');
        message.push_str(&tr(
            "Save your edits separately and reload the system before deploying again.",
        ));
        None
    } else if message.contains("fapolicyd-cli --check-rules") {
        Some(PolicyCheck::Rules)
    } else if message.contains("fapolicyd-cli --check-config") {
        Some(PolicyCheck::Config)
    } else {
        None
    };
    log::error!("{message}");
    store.dispatch(Action::AddNotification {
        text: message,
        kind: NotificationKind::Error,
        check,
    });
}

async fn confirm_unsaved(parent: &impl IsA<gtk::Window>, kind: UnsavedChanges) -> bool {
    let editor = tr(match kind {
        UnsavedChanges::Rules => "Rules",
        UnsavedChanges::Config => "Configuration",
        UnsavedChanges::Filter => "Trust filter",
    });
    prompts::confirm(
        parent,
        &strings::unsaved_dialog_title(),
        &strings::unsaved_deploy_text(&editor),
        &strings::cancel(),
        &strings::ok(),
    )
    .await
}

/// Canceling the archive chooser cancels deployment. A remote destination
/// also cannot silently downgrade a requested backup to an optional one.
async fn choose_archive(parent: &impl IsA<gtk::Window>) -> Result<Option<PathBuf>, DeployError> {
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
        Ok(file) => file.path().map(Some).ok_or_else(|| {
            DeployError::Archive(std::io::Error::other(tr("Select a local archive file.")))
        }),
        Err(e)
            if e.matches(gtk::DialogError::Dismissed) || e.matches(gtk::DialogError::Cancelled) =>
        {
            Ok(None)
        }
        Err(e) => Err(DeployError::Archive(std::io::Error::other(e))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_source_locations_and_recovery_paths_on_failure() {
        let detail = "10-site.rules:4: fapolicyd-cli --check-rules rejected the candidate";
        let problem = DeployError::Transaction(std::io::Error::other(detail).into());
        assert_eq!(
            failure_message(&problem, false),
            format!("Deployment failed. {detail}")
        );
        let recovery = fapolicy_app::sys::Error::Recovery(
            Box::new(std::io::Error::other("service restart failed").into()),
            "/tmp/recovery".into(),
        );
        let message = failure_message(&DeployError::Transaction(recovery), true);
        assert!(message.starts_with("Could not finish reverting changes."));
        assert!(message.contains("service restart failed"));
        assert!(message.contains("/tmp/recovery"));
    }
}
