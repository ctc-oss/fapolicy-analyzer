/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::DB;
use crate::load::read_sorted_d_files;
use std::path::Path;
use std::{fs, io};

/// Export a rules database. Only the deployment coordinator, with a
/// reviewed source snapshot, may remove fragments from an existing policy.
pub fn db(db: &DB, to: &Path) -> io::Result<()> {
    if !to.is_dir() {
        if to.is_symlink() || db.source_files().len() != 1 || db.is_empty_rules() {
            return Err(io::Error::other("Invalid single policy file"));
        }
        return fs::write(to, &db.source_files()[0].1);
    }
    let compiled = to.with_file_name("compiled.rules");
    let legacy = to.with_file_name("fapolicyd.rules");
    let files = read_sorted_d_files(to)?;
    if db.document.single.is_some()
        || legacy.try_exists()?
        || legacy.is_symlink()
        || compiled.is_symlink()
    {
        return Err(io::Error::other(
            "Cannot publish fragments over a single or linked policy",
        ));
    }
    let bytes = db.compiled_for(to, db.document.version)?;
    let retained = |p: &Path| {
        db.source_files()
            .iter()
            .find(|(name, _)| Some(name.as_ref()) == p.file_name())
    };
    for path in &files {
        if retained(path).is_none() {
            return Err(io::Error::other(
                "Unreviewed rule fragment in export directory",
            ));
        }
        if path.is_symlink()
            && !retained(path).is_some_and(|(_, text)| {
                fs::read(path).is_ok_and(|on_disk| on_disk == text.as_bytes())
            })
        {
            return Err(io::Error::other("Cannot edit a linked rule fragment"));
        }
    }
    for (name, body) in db.source_files() {
        let path = to.join(name);
        if !fs::read(&path).is_ok_and(|bytes| bytes == body.as_bytes()) {
            fs::write(&path, body)?;
        }
    }
    fs::write(compiled, bytes)
}

pub fn compiled_rules(db: &DB, path: &Path) -> io::Result<()> {
    fs::write(path, db.compiled()?)
}
