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

//! Autosave files: `<basename>_<YYYYmmdd_HHMMSS_ffffff>.json`, the same names the
//! Python UI used, so either UI can restore the other's session after a crash.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gtk::glib;

/// The set of autosave files for one basename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutosaveFiles {
    basename: PathBuf,
}

impl AutosaveFiles {
    pub fn new(basename: impl Into<PathBuf>) -> AutosaveFiles {
        AutosaveFiles {
            basename: basename.into(),
        }
    }

    /// Existing autosave files, oldest first (timestamps sort lexically).
    /// Equivalent to `glob(basename + "_*.json")`.
    pub fn existing(&self) -> Vec<PathBuf> {
        let Some(prefix) = self.prefix() else {
            return Vec::new();
        };
        let dir = self.dir();
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with(&prefix) && name.ends_with(".json")
            })
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        files.sort();
        files
    }

    /// A new, unused autosave path stamped with the local time.
    pub fn next_path(&self) -> PathBuf {
        let stamp = timestamp();
        let candidate = self.path_for(&stamp);
        if !candidate.exists() {
            return candidate;
        }
        // Two saves within the same microsecond; keep the name sortable and unique.
        (1u32..)
            .map(|n| self.path_for(&format!("{stamp}{n:03}")))
            .find(|path| !path.exists())
            .expect("an unused name exists")
    }

    /// Write an autosave file, creating its directory if needed.
    pub fn write(&self, path: &Path, contents: &str) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, contents)
    }

    fn path_for(&self, stamp: &str) -> PathBuf {
        let mut name = self.basename.as_os_str().to_owned();
        name.push(format!("_{stamp}.json"));
        PathBuf::from(name)
    }

    fn prefix(&self) -> Option<String> {
        self.basename
            .file_name()
            .map(|name| format!("{}_", name.to_string_lossy()))
    }

    fn dir(&self) -> PathBuf {
        match self.basename.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        }
    }
}

/// Local time as `YYYYmmdd_HHMMSS_ffffff`, the Python `strftime("%Y%m%d_%H%M%S_%f")`.
pub fn timestamp() -> String {
    glib::DateTime::now_local()
        .ok()
        .and_then(|now| {
            let base = now.format("%Y%m%d_%H%M%S").ok()?;
            Some(format!("{base}_{:06}", now.microsecond()))
        })
        .unwrap_or_else(|| "00000000_000000_000000".to_string())
}

/// Remove files, logging (not failing on) any that are already gone.
pub fn remove_all(paths: &[PathBuf]) {
    for path in paths {
        if let Err(e) = fs::remove_file(path) {
            if e.kind() != io::ErrorKind::NotFound {
                log::warn!("could not remove autosave {}: {e}", path.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_and_sort_by_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let files = AutosaveFiles::new(dir.path().join("fapolicy-analyzer.tmp"));
        assert!(files.existing().is_empty());

        let first = files.next_path();
        files.write(&first, "[]").expect("write");
        let second = files.next_path();
        files.write(&second, "[]").expect("write");
        assert_ne!(first, second);

        // unrelated files are ignored
        fs::write(dir.path().join("fapolicy-analyzer.tmp.json"), "").expect("write");
        fs::write(dir.path().join("other_20260101.json"), "").expect("write");

        assert_eq!(files.existing(), vec![first.clone(), second]);
        let name = first
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        assert!(name.starts_with("fapolicy-analyzer.tmp_"), "{name}");
        assert_eq!(
            name.len(),
            "fapolicy-analyzer.tmp_".len() + "YYYYmmdd_HHMMSS_ffffff".len() + 5
        );
    }

    #[test]
    fn creates_missing_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let files = AutosaveFiles::new(dir.path().join("state/sub/session"));
        let path = files.next_path();
        files.write(&path, "[]").expect("write");
        assert_eq!(files.existing(), vec![path]);
    }

    #[test]
    fn missing_directory_lists_nothing() {
        assert!(AutosaveFiles::new("/no/such/dir/session")
            .existing()
            .is_empty());
    }
}
