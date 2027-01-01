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

use std::path::Path;

use fapolicy_trust::ops::Changeset as TrustChanges;

use crate::operations::apply_changesets;
use crate::store::{Changeset, Store};

/// Add files to the ancillary trust (or refresh their size/hash if already there).
pub async fn add_files<P: AsRef<Path>>(store: &Store, paths: &[P]) {
    let mut changes = TrustChanges::new();
    for path in paths {
        match path.as_ref().to_str() {
            Some(path) => changes.add(path),
            None => log::warn!("skipping non UTF-8 path {}", path.as_ref().display()),
        }
    }
    apply(store, changes).await;
}

/// Remove files from the ancillary trust.
pub async fn delete_files(store: &Store, paths: &[String]) {
    let mut changes = TrustChanges::new();
    for path in paths {
        changes.del(path);
    }
    apply(store, changes).await;
}

async fn apply(store: &Store, changes: TrustChanges) {
    if !changes.is_empty() {
        apply_changesets(store, vec![Changeset::Trust(changes)]).await;
    }
}
