/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::DB;
use crate::error::Error;
use rayon::prelude::*;
use std::sync::Arc;

/// Collect disk observations outside the LMDB transaction. Keep the
/// identities and diagnostics for all rows, even if a file is unreadable.
pub fn disk_sync(db: &DB) -> Result<DB, Error> {
    let mut checked = db.clone();
    checked.active = Arc::new(
        db.active()
            .par_iter()
            .map(|r| r.clone().checked())
            .collect(),
    );
    checked
        .editable_mut()
        .par_bridge()
        .for_each(|r| *r = r.clone().checked());
    Ok(checked)
}
