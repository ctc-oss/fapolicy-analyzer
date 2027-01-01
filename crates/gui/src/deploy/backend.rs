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

//! Blocking deploy steps; callers run these on a worker thread.
//!
//! - [`deploy`] replaces `daemon::deploy` in fapolicy-pyo3 (also used for rollback).
//! - [`snapshot`] replaces `util/fapd_dbase.py`.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use fapolicy_daemon::svc::{wait_for_service, Handle, State};
use flate2::write::GzEncoder;
use flate2::Compression;
use thiserror::Error;

use crate::store::SystemState;

/// Seconds to wait for fapolicyd to stop or start.
const SERVICE_TIMEOUT_SECS: usize = 15;

/// Default backup archive basename, under the application state dir.
const BACKUP_BASENAME: &str = "Fapolicyd_Backup";
/// Default backups kept (`giBackupFileMaxCount`).
const BACKUPS_KEPT: usize = 3;
/// Optional list of paths to back up, one per line, in the config dir.
const BACKUP_MANIFEST: &str = "fapolicy_backup_manifest.txt";
const DEFAULT_BACKUP_PATHS: [&str; 2] = ["/var/lib/fapolicyd/", "/etc/fapolicyd/"];

#[derive(Debug, Error)]
pub enum DeployError {
    #[error("fapolicyd service: {0}")]
    Service(#[from] fapolicy_daemon::error::Error),
    #[error("{0}")]
    Write(#[from] fapolicy_app::sys::Error),
}

/// Write the system state to disk, stopping fapolicyd around the write if it is
/// running and waiting for it to come back.
pub fn deploy(state: &SystemState) -> Result<(), DeployError> {
    let handle = Handle::default();
    if !handle.active()? {
        log::info!("fapolicyd is not running; writing configuration only");
        fapolicy_app::sys::deploy_app_state(state)?;
        return Ok(());
    }

    log::info!("stopping fapolicyd to deploy");
    handle.stop()?;
    wait_for_service(&handle, State::Inactive, SERVICE_TIMEOUT_SECS)?;
    let written = fapolicy_app::sys::deploy_app_state(state);
    // Start the daemon again even if the write failed, so it is not left stopped.
    log::info!("starting fapolicyd");
    let started = handle
        .start()
        .and_then(|_| wait_for_service(&handle, State::Active, SERVICE_TIMEOUT_SECS));
    written?;
    started?;
    Ok(())
}

/// Archive fapolicyd's data and configuration.
///
/// With `archive` set (the user picked a file), that file is written. Otherwise a
/// timestamped archive is written to the state dir and only the newest three of
/// those are kept. Returns the archive path.
pub fn snapshot(archive: Option<&Path>, stamp: &str) -> io::Result<PathBuf> {
    let state_dir = PathBuf::from(fapolicy_app::cfg::log_dir());
    let manifest = Path::new(&fapolicy_app::cfg::config_dir()).join(BACKUP_MANIFEST);
    let sources = backup_sources(&manifest);

    match archive {
        Some(path) => {
            write_archive(path, &sources)?;
            Ok(path.to_path_buf())
        }
        None => {
            let path = state_dir.join(format!("{BACKUP_BASENAME}_{stamp}.tgz"));
            fs::create_dir_all(&state_dir)?;
            write_archive(&path, &sources)?;
            rotate_backups(&state_dir, BACKUPS_KEPT);
            Ok(path)
        }
    }
}

/// Paths listed in the manifest, or the fapolicyd defaults when there is none.
fn backup_sources(manifest: &Path) -> Vec<PathBuf> {
    match fs::read_to_string(manifest) {
        Ok(text) => text
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect(),
        Err(_) => DEFAULT_BACKUP_PATHS.iter().map(PathBuf::from).collect(),
    }
}

/// A gzip'd tar of `sources`, stored without the leading `/` like Python's tarfile.
/// A partially written archive is removed if anything fails.
pub fn write_archive(archive: &Path, sources: &[PathBuf]) -> io::Result<()> {
    let result = write_archive_contents(archive, sources);
    if result.is_err() {
        if let Err(e) = fs::remove_file(archive) {
            if e.kind() != io::ErrorKind::NotFound {
                log::warn!(
                    "could not remove partial archive {}: {e}",
                    archive.display()
                );
            }
        }
    }
    result
}

fn write_archive_contents(archive: &Path, sources: &[PathBuf]) -> io::Result<()> {
    let file = File::create(archive)?;
    let mut tar = tar::Builder::new(GzEncoder::new(file, Compression::default()));
    for source in sources {
        let name = source.strip_prefix("/").unwrap_or(source);
        if source.is_dir() {
            tar.append_dir_all(name, source)?;
        } else {
            tar.append_path_with_name(source, name)?;
        }
    }
    tar.into_inner()?.finish()?;
    Ok(())
}

/// Delete all but the newest `keep` default backups in `dir`.
fn rotate_backups(dir: &Path, keep: usize) {
    let prefix = format!("{BACKUP_BASENAME}_");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut backups: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".tgz"))
        })
        .collect();
    backups.sort();
    let excess = backups.len().saturating_sub(keep);
    for old in &backups[..excess] {
        log::debug!("removing old backup {}", old.display());
        if let Err(e) = fs::remove_file(old) {
            log::warn!("could not remove {}: {e}", old.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use flate2::read::GzDecoder;

    use super::*;

    #[test]
    fn archive_strips_leading_slash_and_recurses() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join("data");
        fs::create_dir_all(data.join("sub")).expect("mkdir");
        fs::write(data.join("sub/trust.db"), b"lmdb").expect("write");
        let single = dir.path().join("fapolicyd.conf");
        fs::write(&single, b"permissive = 0\n").expect("write");

        let archive = dir.path().join("out.tgz");
        write_archive(&archive, &[data.clone(), single.clone()]).expect("archive");

        let mut names = Vec::new();
        let mut tar = tar::Archive::new(GzDecoder::new(File::open(&archive).expect("open")));
        for entry in tar.entries().expect("entries") {
            let mut entry = entry.expect("entry");
            let name = entry.path().expect("path").display().to_string();
            if name.ends_with("fapolicyd.conf") {
                let mut text = String::new();
                entry.read_to_string(&mut text).expect("read");
                assert_eq!(text, "permissive = 0\n");
            }
            names.push(name);
        }
        let rel = |p: &Path| p.strip_prefix("/").expect("absolute").display().to_string();
        assert!(
            names.contains(&format!("{}/sub/trust.db", rel(&data))),
            "{names:?}"
        );
        assert!(names.contains(&rel(&single)), "{names:?}");
        assert!(names.iter().all(|n| !n.starts_with('/')));
    }

    #[test]
    fn missing_source_fails_and_leaves_no_partial_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = dir.path().join("out.tgz");
        let result = write_archive(&archive, &[PathBuf::from("/no/such/fapolicyd")]);
        assert!(result.is_err());
        assert!(!archive.exists());
    }

    #[test]
    fn rotation_keeps_newest() {
        let dir = tempfile::tempdir().expect("tempdir");
        for stamp in ["20260101", "20260102", "20260103", "20260104", "20260105"] {
            fs::write(
                dir.path().join(format!("{BACKUP_BASENAME}_{stamp}.tgz")),
                b"",
            )
            .expect("write");
        }
        fs::write(dir.path().join("unrelated.tgz"), b"").expect("write");
        rotate_backups(dir.path(), 3);
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .expect("dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![
                format!("{BACKUP_BASENAME}_20260103.tgz"),
                format!("{BACKUP_BASENAME}_20260104.tgz"),
                format!("{BACKUP_BASENAME}_20260105.tgz"),
                "unrelated.tgz".to_string(),
            ]
        );
    }

    #[test]
    fn manifest_overrides_defaults() {
        let dir = tempfile::tempdir().expect("tempdir");
        let manifest = dir.path().join("manifest.txt");
        assert_eq!(backup_sources(&manifest).len(), 2);
        fs::write(
            &manifest,
            "/etc/fapolicyd/fapolicyd.conf\n\n/var/lib/fapolicyd/\n",
        )
        .expect("write");
        assert_eq!(
            backup_sources(&manifest),
            vec![
                PathBuf::from("/etc/fapolicyd/fapolicyd.conf"),
                PathBuf::from("/var/lib/fapolicyd/")
            ]
        );
    }
}
