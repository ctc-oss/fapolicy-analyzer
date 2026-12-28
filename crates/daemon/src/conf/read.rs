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
use std::path::PathBuf;

pub fn file(path: PathBuf) -> Result<DB, Error> {
    // Read completely before parsing. A partial configuration must never be editable.
    let text = std::fs::read_to_string(&path).map_err(|err| {
        log::error!("Cannot read configuration {}: {err}", path.display());
        Error::General
    })?;
    // Text buffers treat NUL as an end marker. Loading only a prefix would
    // allow an edit to overwrite the unseen remainder of the file.
    if text.contains('\0') {
        log::error!("Cannot read configuration {}: embedded NUL", path.display());
        return Err(Error::General);
    }
    Ok(parse_text(text))
}

pub fn mem(txt: &str) -> Result<DB, Error> {
    Ok(parse_text(txt.to_owned()))
}

fn parse_text(text: String) -> DB {
    let lines = text.lines().map(parse_line).collect();
    DB::from_text(text, lines)
}

fn parse_line(raw: &str) -> Line {
    let s = raw.trim();
    if s.is_empty() {
        Line::BlankLine
    } else if s.starts_with('#') {
        Line::Comment(s.to_owned())
    } else {
        match parse::token(s) {
            Ok(token) => Line::Valid(token),
            Err((v, _, Error::MalformedConfig)) => Line::Malformed(v.to_owned()),
            Err((lhs, rhs, _)) => Line::Invalid {
                k: lhs.to_owned(),
                v: rhs.to_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_error_after_valid_entry_rejects_config() {
        let file = tempfile::NamedTempFile::new().unwrap();
        for byte in [0xff, 0] {
            let mut bytes = b"permissive = 0\n# comment".to_vec();
            bytes.push(byte);
            bytes.extend_from_slice(b"\nuid = root\n");
            std::fs::write(file.path(), bytes).unwrap();
            assert!(super::file(file.path().to_path_buf()).is_err());
        }
    }
}
