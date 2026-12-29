/*
 * Copyright Concurrent Technologies Corporation 2024
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::filter::error::Error;
use crate::filter::DB;

pub fn file(path: &str) -> Result<DB, Error> {
    if !std::fs::metadata(path)
        .map_err(|e| Error::General(format!("Failed to inspect {path}: {e}")))?
        .is_file()
    {
        return Err(Error::General(format!(
            "Expected a regular filter file at {path}"
        )));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::General(format!("Failed to read {path}: {e}")))?;
    // GTK would display a prefix and let an edit discard the hidden suffix.
    if text.contains('\0') {
        return Err(Error::General(format!("Embedded NUL in {path}")));
    }
    Ok(DB::from_text(text))
}

pub fn mem(txt: &str) -> Result<DB, Error> {
    Ok(DB::from_text(txt.to_owned()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_error_after_valid_entry_rejects_filter() {
        let file = tempfile::NamedTempFile::new().unwrap();
        for byte in [0xff, 0] {
            let mut bytes = b"+ /\n# comment".to_vec();
            bytes.push(byte);
            bytes.extend_from_slice(b"\n - usr/\n");
            std::fs::write(file.path(), bytes).unwrap();
            assert!(super::file(file.path().to_str().unwrap()).is_err());
        }
    }
}
