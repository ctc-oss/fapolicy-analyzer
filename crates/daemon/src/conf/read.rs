/*
 * Copyright Concurrent Technologies Corporation 2023
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::conf::db::Line;
use crate::conf::error::Error;
use crate::conf::{parse, DB};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

fn lines_in_file(path: PathBuf) -> Result<Vec<String>, Error> {
    let reader = File::open(path)
        .map(BufReader::new)
        .map_err(|_| Error::General)?;
    reader
        .lines()
        .collect::<Result<_, _>>()
        .map_err(|_| Error::General)
}

pub fn file(path: PathBuf) -> Result<DB, Error> {
    lines(lines_in_file(path)?)
}

pub fn mem(txt: &str) -> Result<DB, Error> {
    lines(txt.split('\n').map(|s| s.to_string()).collect())
}

fn lines(src: Vec<String>) -> Result<DB, Error> {
    let mut lines = vec![];
    let mut skip_blank = true;

    for s in src {
        let s = s.trim();
        if s.is_empty() {
            if skip_blank {
                continue;
            }
            lines.push(Line::BlankLine);
            skip_blank = true;
        } else if s.starts_with('#') {
            lines.push(Line::Comment(s.to_string()));
            skip_blank = false;
        } else {
            match parse::token(s) {
                Ok(v) => lines.push(Line::Valid(v)),
                Err((lhs, rhs, Error::InvalidLhs(_))) => lines.push(Line::Invalid {
                    k: lhs.to_string(),
                    v: rhs.to_string(),
                }),
                Err((v, _, Error::MalformedConfig)) => lines.push(Line::Malformed(v.to_string())),
                Err((lhs, rhs, _)) => lines.push(Line::Invalid {
                    k: lhs.to_string(),
                    v: rhs.to_string(),
                }),
            };
            skip_blank = false;
        }
    }
    Ok(lines.into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_error_after_valid_entry_rejects_config() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"permissive = 0\n\xff\n").unwrap();
        assert!(super::file(file.path().to_path_buf()).is_err());
    }
}
