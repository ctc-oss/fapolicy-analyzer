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

//! Ancillary trust edits from the trust page (`TrustChangeset` add/delete).

use super::changes::TrustTarget;
use crate::operations::apply_changesets;
use crate::store::{Changeset, Store, TrustActionKind, TrustChanges, TrustEdit};

/// Submit one ordered transaction, including the source of each selected row.
/// A backend read failure abandons the entire selection.
pub async fn files(store: &Store, targets: Vec<TrustTarget>, action: TrustActionKind) {
    if targets.is_empty() {
        return;
    }
    let edits = targets
        .into_iter()
        .map(|target| TrustEdit {
            path: target.path,
            destination: target.destination,
            action,
        })
        .collect();
    apply_changesets(
        store,
        vec![Changeset::Trust(TrustChanges::from_edits(edits))],
    )
    .await;
}
