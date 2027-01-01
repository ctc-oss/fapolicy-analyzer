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
use std::sync::mpsc;
use std::thread;

use super::{format, Changeset, SessionConfig};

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
    /// A manual save such as `session_export.json` must survive cleanup even
    /// when the autosave basename is `session`. Only accept timestamp names.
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
                name.strip_prefix(&prefix)
                    .and_then(|suffix| suffix.strip_suffix(".json"))
                    .is_some_and(is_timestamp)
                    && entry.file_type().is_ok_and(|kind| kind.is_file())
            })
            .map(|entry| entry.path())
            .collect();
        files.sort();
        files
    }

    /// A new, unused autosave path stamped with the local time.
    pub fn next_path(&self) -> PathBuf {
        let stamp = timestamp();
        let mut path = self.path_for(&stamp);
        let mut suffix = 0u64;
        while path.symlink_metadata().is_ok() {
            // Two saves within the same microsecond. Keep their lexical order.
            suffix += 1;
            path = self.path_for(&format!("{stamp}{suffix:03}"));
        }
        path
    }

    /// Write an autosave file, creating its directory if needed.
    pub fn write(&self, path: &Path, contents: &str) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        write_atomic(path, contents)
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

fn is_timestamp(stamp: &str) -> bool {
    let mut fields = stamp.split('_');
    let (Some(date), Some(time), Some(micros), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    date.len() == 8
        && time.len() == 6
        && (micros.len() == 6 || micros.len() >= 9)
        && [date, time, micros]
            .iter()
            .all(|field| field.bytes().all(|b| b.is_ascii_digit()))
}

/// Write to a private file in the target directory. Failed writes must not
/// truncate a user's previous session or leave a partial recovery candidate.
pub(super) fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    use glib::FileSetContentsFlags as Flags;
    glib::file_set_contents_full(
        path,
        text.as_bytes(),
        Flags::CONSISTENT | Flags::DURABLE,
        0o600,
    )
    .map_err(io::Error::other)
}

#[derive(Default)]
pub(super) struct Rotation {
    pub(super) written: Vec<PathBuf>,
}

impl Rotation {
    pub(super) fn save(
        &mut self,
        files: &AutosaveFiles,
        count: usize,
        changes: &[Changeset],
    ) -> bool {
        if changes.is_empty() {
            remove_all(&self.written);
            self.written.clear();
            return true;
        }
        let path = files.next_path();
        if let Err(e) = files.write(&path, &format::to_json(changes)) {
            log::warn!("autosave to {} failed: {e}", path.display());
            return false;
        }
        log::debug!("autosaved to {}", path.display());
        self.written.push(path);
        let excess = self.written.len().saturating_sub(count.max(1));
        remove_all(&self.written[..excess]);
        self.written.drain(..excess);
        true
    }
}

pub(super) enum Job {
    Save(Vec<Changeset>),
    Retire(Vec<PathBuf>),
    Shutdown,
}

/// A single writer preserves notification order even when a slow disk
/// overlaps multiple saves. No GTK objects or store borrows cross threads.
pub(super) struct Writer {
    pub send: mpsc::Sender<Job>,
    task: thread::JoinHandle<()>,
}

impl Writer {
    pub fn new(config: &SessionConfig) -> io::Result<Self> {
        let files = AutosaveFiles::new(&config.autosave_basename);
        let count = config.max_autosave_files;
        let (send, receive) = mpsc::channel();
        let task = thread::Builder::new()
            .name("autosave".into())
            .spawn(move || {
                let mut rotation = Rotation::default();
                let mut saved = false;
                for job in receive {
                    match job {
                        Job::Save(changes) => saved = rotation.save(&files, count, &changes),
                        Job::Retire(previous) => {
                            // The store subscriber queued the restored draft first.
                            if saved {
                                remove_all(&previous);
                            }
                        }
                        Job::Shutdown => {
                            remove_all(&rotation.written);
                            break;
                        }
                    }
                }
            })?;
        Ok(Self { send, task })
    }

    pub fn shutdown(self) {
        let _ = self.send.send(Job::Shutdown);
        if self.task.join().is_err() {
            log::warn!("autosave writer stopped unexpectedly");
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

/// Preserve a newer, failed candidate outside the rotation pattern before
/// allowing cleanup of its original name. Never replace an earlier recovery.
pub(super) fn protect(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let mut recovery = std::ffi::OsString::from("unrestored-");
    recovery.push(name);
    match fs::hard_link(path, path.with_file_name(recovery)) {
        Ok(()) => true,
        Err(error) => {
            log::warn!("leaving {} in place: {error}", path.display());
            false
        }
    }
}

/// Remove known autosaves, allowing for files already gone.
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
    fn failed_write_does_not_rotate_away_the_last_good_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let good = AutosaveFiles::new(dir.path().join("session"));
        let mut rotation = Rotation::default();
        let changes = [super::super::tests::rules_changeset()];
        assert!(rotation.save(&good, 1, &changes));
        let previous = good.existing();
        let bad = AutosaveFiles::new(previous[0].join("session"));
        assert!(!rotation.save(&bad, 1, &changes));
        assert_eq!(good.existing(), previous);
        assert_eq!(rotation.written, previous);
        assert_eq!(
            fs::read_to_string(&previous[0]).expect("previous"),
            format::to_json(&changes)
        );
    }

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
        fs::write(dir.path().join("fapolicy-analyzer.tmp_export.json"), "").expect("write");
        std::os::unix::fs::symlink(
            &first,
            dir.path()
                .join("fapolicy-analyzer.tmp_20260101_000000_000000.json"),
        )
        .expect("symlink");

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
