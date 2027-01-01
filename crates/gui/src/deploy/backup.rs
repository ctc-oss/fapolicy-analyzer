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

//! Pre-deployment backups, replacing `util/fapd_dbase.py`. Run on a worker.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

use flate2::write::GzEncoder;
use flate2::Compression;
use tempfile::NamedTempFile;

const BACKUP_BASENAME: &str = "Fapolicyd_Backup";
const BACKUPS_KEPT: usize = 3;
const BACKUP_MANIFEST: &str = "fapolicy_backup_manifest.txt";
const DEFAULT_BACKUP_PATHS: [&str; 2] = ["/var/lib/fapolicyd", "/etc/fapolicyd"];

/// A custom manifest may omit the policy paths. A chosen archive must
/// never replace one of them or introduce a file that changes rule loading.
pub fn check_destination(path: &Path, cfg: &fapolicy_app::sys::Config) -> io::Result<()> {
    let dest = resolved_path(path)?;
    let rules = Path::new(&cfg.rules_file_path);
    let filter = Path::new(&cfg.trust_filter_conf_path);
    let output = path.metadata().ok();
    for source in [
        PathBuf::from(&cfg.config_file_path),
        filter.to_owned(),
        filter.with_file_name("rpm-filter.conf"),
        filter.with_file_name("fapolicyd-filter.conf"),
        rules.to_owned(),
        rules.with_file_name("compiled.rules"),
        rules.with_file_name("fapolicyd.rules"),
        PathBuf::from(&cfg.trust_dir_path),
        PathBuf::from(&cfg.trust_file_path),
        PathBuf::from(&cfg.trust_lmdb_path),
        PathBuf::from(&cfg.system_trust_path),
    ] {
        if dest.starts_with(resolved_path(&source)?)
            || output
                .as_ref()
                .is_some_and(|out| source.metadata().is_ok_and(|src| same_file(out, &src)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Backup destination overlaps {}", source.display()),
            ));
        }
    }
    Ok(())
}

/// Resolve a parent alias even for a path that has not yet been created.
fn resolved_path(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let abs = std::path::absolute(path)?;
            if let (Some(parent), Some(name)) = (abs.parent(), abs.file_name()) {
                match parent.canonicalize() {
                    Ok(parent) => return Ok(parent.join(name)),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(abs)
        }
        result => result,
    }
}

/// Python's `app_state_dir_prefix` selects `app_data_dir()`. A user-selected
/// archive is independent of automatic backup naming and rotation.
pub fn snapshot(archive: Option<&Path>, stamp: &str) -> io::Result<PathBuf> {
    snapshot_in(
        archive,
        stamp,
        Path::new(&fapolicy_app::cfg::data_dir()),
        &Path::new(&fapolicy_app::cfg::config_dir()).join(BACKUP_MANIFEST),
    )
}

fn snapshot_in(
    archive: Option<&Path>,
    stamp: &str,
    dir: &Path,
    manifest: &Path,
) -> io::Result<PathBuf> {
    if let Some(path) = archive {
        check_manual_name(path, dir, manifest)?;
    }
    let sources = backup_sources(manifest)?;
    if let Some(path) = archive {
        write_archive(path, &sources, true)?;
        return Ok(path.to_owned());
    }

    if !is_timestamp(stamp) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid backup timestamp",
        ));
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let path = dir.join(format!("{BACKUP_BASENAME}_{stamp}.tgz"));
    write_archive(&path, &sources, false)?;
    if let Err(error) = rotate_backups(dir, &path) {
        log::warn!("Could not rotate backups in {}: {error}", dir.display());
    }
    Ok(path)
}

/// An explicit backup must survive the automatic rotation that follows it.
/// Compare directory identities so aliases also work for nonexistent files.
fn check_manual_name(path: &Path, dir: &Path, manifest: &Path) -> io::Result<()> {
    let parent = |p: &Path| {
        p.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .metadata()
    };
    let output_dir = parent(path)?;
    if is_automatic_name(path) && dir.metadata().is_ok_and(|d| same_file(&d, &output_dir)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Backup destination is reserved for automatic rotation",
        ));
    }
    let same_name = path.file_name() == manifest.file_name()
        && parent(manifest).is_ok_and(|d| same_file(&d, &output_dir));
    let linked = matches!(
        (path.symlink_metadata(), manifest.symlink_metadata()),
        (Ok(output), Ok(list)) if same_file(&output, &list)
    );
    if same_name || linked {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Backup destination is the backup manifest",
        ));
    }
    Ok(())
}

/// A missing manifest selects the defaults. A broken or empty manifest must
/// never produce an apparently successful backup of the wrong files.
fn backup_sources(manifest: &Path) -> io::Result<Vec<PathBuf>> {
    match manifest.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(DEFAULT_BACKUP_PATHS.iter().map(PathBuf::from).collect());
        }
        Err(error) => return Err(error),
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected a regular backup manifest",
            ));
        }
        Ok(_) => {}
    }
    let sources: Vec<_> = fs::read_to_string(manifest)?
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        // Strip trailing separators so a symlink to a directory stays a link.
        .map(|source| Path::new(source).components().collect::<PathBuf>())
        .collect();
    if sources.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Empty backup manifest",
        ));
    }
    Ok(sources)
}

/// Write a private file beside the destination. Only publish after the tar
/// trailer, gzip checksum and file sync have all succeeded. A failed save
/// drops the temporary file without truncating a prior archive.
fn write_archive(archive: &Path, sources: &[PathBuf], replace: bool) -> io::Result<()> {
    let parent = archive
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent.canonicalize()?;
    let existing = match archive.symlink_metadata() {
        Ok(meta) if replace && meta.is_file() => Some(meta),
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Backup destination already exists or is not a regular file",
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    for source in sources {
        let meta = source.symlink_metadata()?;
        if (meta.is_dir() && parent.starts_with(source.canonicalize()?))
            || existing.as_ref().is_some_and(|dest| same_file(dest, &meta))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Backup destination overlaps a backup source",
            ));
        }
    }
    let mut temp = NamedTempFile::new_in(&parent)?;
    let mut tar = tar::Builder::new(GzEncoder::new(temp.as_file_mut(), Compression::default()));
    tar.follow_symlinks(false);
    append_sources(&mut tar, sources, &parent.metadata()?)?;
    tar.into_inner()?.finish()?.sync_all()?;
    if existing.is_some() {
        temp.persist(archive)
    } else {
        temp.persist_noclobber(archive)
    }
    .map_err(|error| error.error)?;
    Ok(())
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

/// Follow Python tarfile's source order, sorted directory traversal, relative
/// member names, and symbolic and hard link representation.
fn append_sources<W: Write>(
    tar: &mut tar::Builder<W>,
    sources: &[PathBuf],
    output_dir: &fs::Metadata,
) -> io::Result<()> {
    let mut links = HashMap::<(u64, u64), PathBuf>::new();
    let mut stack: Vec<_> = sources.iter().rev().cloned().collect();
    while let Some(source) = stack.pop() {
        let name = source.strip_prefix("/").unwrap_or(&source);
        let meta = source.symlink_metadata()?;
        if meta.is_dir() {
            // Detect a bind mount alias of the output directory as well.
            if same_file(&meta, output_dir) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Backup destination inside source directory",
                ));
            }
            tar.append_path_with_name(&source, name)?;
            let mut children = fs::read_dir(&source)?
                .map(|entry| entry.map(|e| e.path()))
                .collect::<io::Result<Vec<_>>>()?;
            children.sort();
            stack.extend(children.into_iter().rev());
        } else if meta.is_file() {
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&meta);
            if meta.nlink() > 1 {
                let first = links
                    .entry((meta.dev(), meta.ino()))
                    .or_insert_with(|| name.to_owned());
                if first.as_path() != name {
                    header.set_entry_type(tar::EntryType::Link);
                    header.set_size(0);
                    tar.append_link(&mut header, name, first)?;
                    continue;
                }
            }

            // Never copy beyond the size in the tar header, or accept a
            // partial member if a file shrinks during the backup.
            let file = File::open(&source)?;
            if !same_file(&meta, &file.metadata()?) {
                return Err(io::Error::other(format!(
                    "{} changed during backup",
                    source.display()
                )));
            }
            let mut input = file.take(meta.len());
            tar.append_data(&mut header, name, &mut input)?;
            if input.limit() != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("{} truncated during backup", source.display()),
                ));
            }
        } else if !meta.file_type().is_socket() {
            tar.append_path_with_name(&source, name)?;
        }
    }
    Ok(())
}

fn is_timestamp(stamp: &str) -> bool {
    stamp.len() == 22
        && stamp.bytes().enumerate().all(|(i, b)| match i {
            8 | 15 => b == b'_',
            _ => b.is_ascii_digit(),
        })
}

fn is_automatic_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(BACKUP_BASENAME))
        .and_then(|suffix| suffix.strip_prefix('_'))
        .and_then(|stamp| stamp.strip_suffix(".tgz"))
        .is_some_and(is_timestamp)
}

/// Retain the just-written archive even if the clock has moved backwards.
/// Never prune symlinks or manually named archives matching only the prefix.
fn rotate_backups(dir: &Path, current: &Path) -> io::Result<()> {
    let mut backups = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if is_automatic_name(&entry.path())
            && entry.file_type()?.is_file()
            && entry.path() != current
        {
            backups.push(entry.path());
        }
    }
    backups.sort();
    for old in backups.iter().rev().skip(BACKUPS_KEPT - 1) {
        if let Err(error) = fs::remove_file(old) {
            log::warn!("Could not remove {}: {error}", old.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{symlink, PermissionsExt};

    use flate2::read::GzDecoder;

    use super::*;

    fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = fs::read_dir(dir)?
            .map(|entry| entry.map(|item| item.path()))
            .collect::<io::Result<Vec<_>>>()?;
        paths.sort();
        Ok(paths)
    }

    #[test]
    fn archive_strips_leading_slash_and_recurses() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let data = dir.path().join("var/lib/fapolicyd");
        let sub = data.join("sub");
        let database = sub.join("trust.db");
        fs::create_dir_all(&sub)?;
        fs::write(&database, b"lmdb")?;
        let config = dir.path().join("fapolicyd.conf");
        fs::write(&config, b"permissive = 0\r\n")?;
        let archive = dir.path().join("out.tgz");
        fs::write(&archive, b"previous archive")?;
        write_archive(&archive, &[data.clone(), config.clone()], true)?;
        assert_eq!(archive.metadata()?.permissions().mode() & 0o777, 0o600);

        let mut tar = tar::Archive::new(GzDecoder::new(File::open(&archive)?));
        let mut actual = Vec::new();
        for entry in tar.entries()? {
            let mut entry = entry?;
            let mut contents = Vec::new();
            entry.read_to_end(&mut contents)?;
            actual.push((entry.path()?.into_owned(), contents));
        }
        let expected = [
            (data, b"".to_vec()),
            (sub, b"".to_vec()),
            (database, b"lmdb".to_vec()),
            (config, b"permissive = 0\r\n".to_vec()),
        ]
        .map(|(path, bytes)| (path.strip_prefix("/").expect("absolute").to_owned(), bytes));
        assert_eq!(actual, expected);
        Ok(())
    }

    #[test]
    fn tar_members_are_sorted_and_preserve_links_without_following_them() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("tree");
        fs::create_dir(&folder)?;
        fs::write(folder.join("c"), b"payload")?;
        fs::hard_link(folder.join("c"), folder.join("a"))?;
        symlink("..", folder.join("b"))?;
        let link = dir.path().join("link");
        symlink("tree", &link)?;
        let manifest = dir.path().join("manifest");
        fs::write(
            &manifest,
            format!("{}\n{}/\n", folder.display(), link.display()),
        )?;
        let archive = dir.path().join("out.tgz");
        snapshot_in(Some(&archive), "", dir.path(), &manifest)?;
        let mut tar = tar::Archive::new(GzDecoder::new(File::open(&archive)?));
        let mut entries = tar.entries()?;
        let mut next = || entries.next().expect("archive member");
        assert!(next()?.header().entry_type().is_dir());
        assert!(next()?.header().entry_type().is_file());
        let child = next()?;
        assert!(child.header().entry_type().is_symlink());
        assert_eq!(child.link_name()?.as_deref(), Some(Path::new("..")));
        let hard = next()?;
        assert!(hard.header().entry_type().is_hard_link());
        let expected = folder.join("a");
        assert_eq!(
            hard.link_name()?.as_deref(),
            expected.strip_prefix("/").ok()
        );
        let root = next()?;
        assert!(root.header().entry_type().is_symlink());
        assert_eq!(root.link_name()?.as_deref(), Some(Path::new("tree")));
        assert!(entries.next().is_none());
        Ok(())
    }

    #[test]
    fn missing_source_fails_and_leaves_no_partial_archive() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("out.tgz");
        let missing = dir.path().join("missing");
        assert!(write_archive(&archive, &[missing], true).is_err());
        assert!(files(dir.path())?.is_empty());
        Ok(())
    }

    #[test]
    fn failure_after_first_member_preserves_existing_archive_and_cleans_temp() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("out.tgz");
        let data = dir.path().join("data");
        fs::write(&archive, b"previous")?;
        fs::write(&data, b"test")?;
        fs::create_dir(dir.path().join("sub"))?;
        let before = files(dir.path())?;
        // Both files can be read. The second tar member name is invalid.
        assert!(write_archive(&archive, &[data, dir.path().join("sub/../data")], true).is_err());
        assert_eq!(fs::read(&archive)?, b"previous");
        assert_eq!(files(dir.path())?, before);
        Ok(())
    }

    #[test]
    fn rejects_overlapping_destinations_and_symlinks() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let data = dir.path().join("policy");
        fs::create_dir(&data)?;
        let file = data.join("config");
        fs::write(&file, "policy")?;
        let alias = dir.path().join("alias");
        symlink(&data, &alias)?;
        let link = dir.path().join("out.tgz");
        symlink(&file, &link)?;
        let hard = dir.path().join("hard");
        fs::hard_link(&file, &hard)?;
        let sources = [data.clone()];
        assert!(write_archive(&alias.join("out.tgz"), &sources, true).is_err());
        assert!(write_archive(&link, &sources, true).is_err());
        assert!(write_archive(&hard, std::slice::from_ref(&file), true).is_err());
        assert!(write_archive(&file, std::slice::from_ref(&file), true).is_err());
        assert!(link.is_symlink());
        assert_eq!(fs::read(&file)?, b"policy");
        assert_eq!(files(&data)?, [file]);
        Ok(())
    }

    #[test]
    fn explicit_archive_cannot_overwrite_policy_even_when_manifest_omits_it() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = |name| dir.path().join(name).to_string_lossy().into_owned();
        let cfg = fapolicy_app::sys::Config {
            rules_file_path: file("rules.d"),
            trust_lmdb_path: file("lmdb"),
            system_trust_path: file("rpmdb"),
            trust_dir_path: file("trust.d"),
            trust_file_path: file("trust"),
            syslog_file_path: file("syslog"),
            config_file_path: file("conf"),
            trust_filter_conf_path: file("rpm-filter.conf"),
        };
        fs::create_dir(&cfg.rules_file_path)?;
        fs::create_dir(&cfg.trust_dir_path)?;
        fs::create_dir(&cfg.trust_lmdb_path)?;
        fs::write(&cfg.config_file_path, "permissive = 0\n")?;
        fs::hard_link(&cfg.config_file_path, file("linked"))?;
        symlink(&cfg.rules_file_path, file("alias"))?;
        for name in [
            "rules.d/foo",
            "alias/foo",
            "compiled.rules",
            "fapolicyd.rules",
            "lmdb/data.mdb",
            "trust.d/fragment",
            "trust",
            "conf",
            "linked",
            "rpm-filter.conf",
            "fapolicyd-filter.conf",
        ] {
            assert!(
                check_destination(&dir.path().join(name), &cfg).is_err(),
                "{name}"
            );
        }
        check_destination(&dir.path().join("user-backup.tgz"), &cfg)?;
        Ok(())
    }

    #[test]
    fn manual_archive_cannot_become_a_manifest_or_rotation_target() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("backups");
        let alias = root.path().join("alias");
        let manifest = dir.join(BACKUP_MANIFEST);
        fs::create_dir(&dir)?;
        symlink(&dir, &alias)?;
        for path in [&manifest, &alias.join(BACKUP_MANIFEST)] {
            let error = snapshot_in(Some(path), "", &dir, &manifest).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(!path.exists());
        }
        let source = root.path().join("data");
        fs::write(&source, "policy")?;
        fs::write(&manifest, source.as_os_str().as_encoded_bytes())?;
        let hardlink = root.path().join("manifest-link");
        fs::hard_link(&manifest, &hardlink)?;
        assert!(snapshot_in(Some(&hardlink), "", &dir, &manifest).is_err());
        let name = "Fapolicyd_Backup_20240101_020304_000005.tgz";
        let saved = dir.join(name);
        fs::write(&saved, "earlier backup")?;
        for path in [&saved, &alias.join(name)] {
            let error = snapshot_in(Some(path), "", &dir, &manifest).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(fs::read(path)?, b"earlier backup");
        }
        let outside = root.path().join(name);
        assert_eq!(snapshot_in(Some(&outside), "", &dir, &manifest)?, outside);
        Ok(())
    }

    #[test]
    fn rotation_keeps_newest() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let dest = dir.path().join("backups");
        let manifest = dir.path().join("manifest");
        let data = dir.path().join("data");
        fs::write(&data, "old")?;
        fs::write(&manifest, data.as_os_str().as_encoded_bytes())?;
        let mut saved = Vec::new();
        for day in 1..=5 {
            let stamp = format!("202601{day:02}_020304_000005");
            let path = snapshot_in(None, &stamp, &dest, &manifest)?;
            assert_eq!(path, dest.join(format!("Fapolicyd_Backup_{stamp}.tgz")));
            saved.push(path);
        }
        assert_eq!(files(&dest)?, saved[2..]);
        assert_eq!(dest.metadata()?.permissions().mode() & 0o777, 0o700);

        let manual = dest.join("Fapolicyd_Backup_export.tgz");
        let link = dest.join("Fapolicyd_Backup_20240101_020304_000005.tgz");
        symlink(&data, &link)?;
        snapshot_in(Some(&manual), "", &dest, &manifest)?;
        assert_eq!(files(&dest)?.len(), 5);
        let previous = fs::read(&saved[4])?;
        fs::write(&data, "updated")?;
        assert!(snapshot_in(None, "20260105_020304_000005", &dest, &manifest).is_err());
        assert_eq!(fs::read(&saved[4])?, previous);
        let newest = snapshot_in(None, "20260106_020304_000005", &dest, &manifest)?;
        assert_eq!(
            files(&dest)?,
            [link, saved[3].clone(), saved[4].clone(), newest, manual]
        );
        Ok(())
    }

    #[test]
    fn manifest_overrides_defaults() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let manifest = dir.path().join("manifest.txt");
        assert_eq!(
            backup_sources(&manifest)?,
            DEFAULT_BACKUP_PATHS.map(PathBuf::from)
        );
        fs::write(
            &manifest,
            "/etc/fapolicyd/fapolicyd.conf  \r\n\n/var/lib/fapolicyd/\n",
        )?;
        assert_eq!(
            backup_sources(&manifest)?,
            [
                PathBuf::from("/etc/fapolicyd/fapolicyd.conf"),
                PathBuf::from("/var/lib/fapolicyd")
            ]
        );
        Ok(())
    }

    #[test]
    fn bad_manifest_never_falls_back_to_default_sources() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let manifest = dir.path().join("manifest.txt");
        fs::write(&manifest, b" \n\t")?;
        assert!(backup_sources(&manifest).is_err());
        fs::write(&manifest, b"\xff")?;
        assert!(backup_sources(&manifest).is_err());
        assert!(backup_sources(dir.path()).is_err());
        symlink("missing", dir.path().join("broken"))?;
        assert!(backup_sources(&dir.path().join("broken")).is_err());
        Ok(())
    }
}
