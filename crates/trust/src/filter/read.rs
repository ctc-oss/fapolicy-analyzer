/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::filter::error::Error;
use crate::filter::{parse, DB};
use std::fs::File;
use std::io::{BufRead, BufReader};

pub fn file(path: &str) -> Result<DB, Error> {
    let reader = File::open(path)
        .map(BufReader::new)
        .map_err(|_| Error::General("Parse file".to_owned()))?;
    let src = reader
        .lines()
        .collect::<Result<_, _>>()
        .map_err(|e| Error::General(format!("Failed to read {path}: {e}")))?;
    lines(src)
}

pub fn mem(txt: &str) -> Result<DB, Error> {
    lines(txt.split('\n').map(|s| s.to_string()).collect())
}

fn lines(src: Vec<String>) -> Result<DB, Error> {
    Ok(parse::lines(src).into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_error_after_valid_entry_rejects_filter() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"+ /\n\xff\n").unwrap();
        assert!(super::file(file.path().to_str().unwrap()).is_err());
    }
}
