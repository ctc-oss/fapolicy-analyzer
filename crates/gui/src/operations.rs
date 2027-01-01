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

use gtk::gio;

use crate::i18n::tr;
use crate::store::{Action, Changeset, NotificationKind, Store};

/// Apply changesets on top of the current system, on a worker thread, and record
/// them in the store (`apply_changesets` in the Python UI). Returns whether they
/// were applied; on failure the user is notified and the store is unchanged.
pub async fn apply_changesets(store: &Store, changesets: Vec<Changeset>) -> bool {
    if changesets.is_empty() {
        return true;
    }
    let Some(system) = store.state().system.clone() else {
        log::warn!("no system loaded; {} changesets ignored", changesets.len());
        return false;
    };

    let to_apply = changesets.clone();
    let result = gio::spawn_blocking(move || {
        // Each apply returns a new state; start from the shared one to avoid a copy.
        let (first, rest) = to_apply.split_first().expect("checked non-empty above");
        rest.iter()
            .fold(first.apply_to(&system), |current, changeset| {
                changeset.apply_to(&current)
            })
    })
    .await;

    match result {
        Ok(system) => {
            store.dispatch(Action::ChangesetsApplied { changesets, system });
            true
        }
        Err(_) => {
            log::error!("applying {} changesets failed", changesets.len());
            store.notify_user(tr("Error applying changes"), NotificationKind::Error);
            false
        }
    }
}
