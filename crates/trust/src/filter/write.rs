/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::filter::DB;
use std::io;
use std::path::Path;

pub fn db(db: &DB, to: &Path) -> Result<(), io::Error> {
    if let Some(message) = db.first_error() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
    }
    std::fs::write(to, db.text())
}
