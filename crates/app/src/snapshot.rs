/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! A recovery copy covers the policy files of one resource, never the live
//! LMDB environment. Keep disk identity separate from the parsed editor model.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{fchown, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    File(PathBuf),
    Rules(PathBuf),
    Trust {
        directory: PathBuf,
        primary: PathBuf,
        skip_temporary: bool,
    },
}

impl Source {
    fn directory(&self) -> Option<&Path> {
        match self {
            Source::File(_) => None,
            Source::Rules(dir) => Some(dir),
            Source::Trust { directory, .. } => Some(directory),
        }
    }

    fn primary(&self) -> io::Result<PathBuf> {
        match self {
            Source::File(path) | Source::Trust { primary: path, .. } => Ok(path.clone()),
            Source::Rules(dir) => Ok(dir
                .parent()
                .ok_or_else(|| io::Error::other("Missing rules parent"))?
                .join("compiled.rules")),
        }
    }

    pub fn read(&self) -> io::Result<Snapshot> {
        let primary = self.primary()?;
        let parent = primary.parent().ok_or_else(|| unsafe_path(&primary))?;
        let primary_parent = metadata(parent)?.map(|meta| (meta.dev(), meta.ino()));
        let mut files = BTreeMap::from([(primary.clone(), Original::read(&primary)?)]);
        let mut directory = None;
        if let Some(dir) = self.directory() {
            if let Some(meta) = metadata(dir)? {
                if !meta.is_dir() {
                    return Err(unsafe_path(dir));
                }
                directory = Some(Identity::from(&meta));
                let paths = if let Self::Trust { skip_temporary, .. } = self {
                    fapolicy_trust::read::read_sorted_d_files_for(dir, *skip_temporary)?
                } else {
                    fs::read_dir(dir)?
                        .map(|entry| entry.map(|e| e.path()))
                        .filter(|path| {
                            path.as_ref().map_or(true, |p| {
                                p.as_os_str().as_encoded_bytes().ends_with(b".rules")
                            })
                        })
                        .collect::<io::Result<Vec<_>>>()?
                };
                for path in paths {
                    files.insert(path.clone(), Original::read(&path)?);
                }
            }
        }
        Ok(Snapshot {
            source: self.clone(),
            primary_parent,
            directory,
            files,
        })
    }
}

fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn unsafe_path(path: &Path) -> io::Error {
    io::Error::other(format!("Unsafe deployment path {}", path.display()))
}

#[derive(Debug, PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
    mode: u32,
    uid: u32,
    gid: u32,
    links: u64,
}

impl From<&Metadata> for Identity {
    fn from(m: &Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            mode: m.mode(),
            uid: m.uid(),
            gid: m.gid(),
            links: m.nlink(),
        }
    }
}

fn label(file: &File) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = vec![0; 65536];
    // SAFETY: the live descriptor and writable buffer cover this entire call.
    let n = unsafe {
        libc::fgetxattr(
            file.as_raw_fd(),
            c"security.selinux".as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
        )
    };
    if n < 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENODATA | libc::EOPNOTSUPP) => Ok(None),
            _ => Err(error),
        };
    }
    bytes.truncate(n as usize);
    Ok(Some(bytes))
}

#[derive(Debug, PartialEq, Eq)]
struct Original {
    identity: Identity,
    modified: SystemTime,
    label: Option<Vec<u8>>,
    bytes: Vec<u8>,
}

impl Original {
    fn read(path: &Path) -> io::Result<Option<Self>> {
        let Some(meta) = metadata(path)? else {
            return Ok(None);
        };
        if !meta.is_file() {
            return Err(unsafe_path(path));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let identity = Identity::from(&meta);
        if identity != Identity::from(&file.metadata()?) {
            return Err(unsafe_path(path));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(Some(Self {
            identity,
            modified: meta.modified()?,
            label: label(&file)?,
            bytes,
        }))
    }

    fn restore(&self, path: &Path, current: Option<&Original>) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(current.is_none())
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600)
            .open(path)?;
        if let Some(expected) = current {
            if Identity::from(&file.metadata()?) != expected.identity {
                return Err(unsafe_path(path));
            }
            file.set_len(0)?;
        }
        file.write_all(&self.bytes)?;
        let id = &self.identity;
        let m = file.metadata()?;
        if (m.uid(), m.gid()) != (id.uid, id.gid) {
            fchown(&file, Some(id.uid), Some(id.gid))?;
        }
        file.set_permissions(Permissions::from_mode(id.mode))?;
        if let Some(bytes) = &self.label {
            if label(&file)? != self.label {
                // SAFETY: the live descriptor and initialized label are valid through the call.
                let rc = unsafe {
                    libc::fsetxattr(
                        file.as_raw_fd(),
                        c"security.selinux".as_ptr(),
                        bytes.as_ptr().cast(),
                        bytes.len(),
                        0,
                    )
                };
                if rc != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        file.set_modified(self.modified)?;
        file.sync_all()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    source: Source,
    primary_parent: Option<(u64, u64)>,
    directory: Option<Identity>,
    files: BTreeMap<PathBuf, Option<Original>>,
}

impl Snapshot {
    pub fn check(&self) -> io::Result<()> {
        let current = self.source.read().map_err(|e| {
            io::Error::other(format!("Deployment conflict in {:?}: {e}", self.source))
        })?;
        if current != *self {
            return Err(io::Error::other(format!(
                "Deployment conflict in {:?}. Reload before retrying.",
                self.source
            )));
        }
        Ok(())
    }

    // ExecStartPre runs fagenrules. It may replace the generated output
    // after our writer returns. A changed fragment is still a conflict.
    pub fn after_restart(&mut self) -> io::Result<()> {
        let Source::Rules(directory) = &self.source else {
            return self.check();
        };
        let current = self.source.read()?;
        if current == *self {
            return Ok(());
        }
        let compiled = self.source.primary()?;
        let header = format!(
            "## This file is automatically generated from {}\n",
            directory.display()
        );
        let generated = current.files[&compiled].as_ref().is_some_and(|file| {
            file.identity.links == 1 && file.bytes.starts_with(header.as_bytes())
        });
        if generated
            && self.directory == current.directory
            && self.primary_parent == current.primary_parent
            && self.files.len() == current.files.len()
            && self
                .files
                .iter()
                .all(|(path, file)| *path == compiled || current.files.get(path) == Some(file))
        {
            *self = current;
            return Ok(());
        }
        Err(io::Error::other(format!(
            "Deployment conflict in {} during restart",
            directory.display()
        )))
    }

    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.keys()
    }

    pub fn inputs(&self) -> impl Iterator<Item = &[u8]> {
        self.files.iter().filter_map(|(path, original)| {
            if let Source::Rules(dir) = &self.source {
                if !path.starts_with(dir) {
                    return None;
                }
            }
            original.as_ref().map(|file| file.bytes.as_slice())
        })
    }

    pub fn validate(&self, source: &Source, lmdb: &Path, outputs: &[PathBuf]) -> io::Result<()> {
        if source != &self.source {
            return Err(io::Error::other("Deployment target has changed"));
        }
        let protected = match lmdb.canonicalize() {
            Ok(path) => path,
            Err(e) if e.kind() == io::ErrorKind::NotFound => std::path::absolute(lmdb)?,
            Err(e) => return Err(e),
        };
        for path in self.files.keys().chain(outputs) {
            let original = self.files.get(path).and_then(Option::as_ref);
            if path.to_str().is_none()
                || std::path::absolute(path)?.starts_with(&protected)
                || matches!(
                    path.file_name().and_then(|s| s.to_str()),
                    Some("data.mdb" | "lock.mdb")
                )
                || original.is_some_and(|f| f.identity.links != 1)
            {
                return Err(unsafe_path(path));
            }
            // Reject aliased parents as well as symlinks at individual paths.
            let parent = path.parent().ok_or_else(|| unsafe_path(path))?;
            if parent.canonicalize()? != std::path::absolute(parent)? {
                return Err(unsafe_path(parent));
            }
        }
        Ok(())
    }

    pub fn restore(&self, current: &Self) -> io::Result<()> {
        if self.source != current.source {
            return Err(io::Error::other("Checkpoint target mismatch"));
        }
        current.check()?;
        for (path, file) in &current.files {
            if file.is_some() && !matches!(self.files.get(path), Some(Some(_))) {
                fs::remove_file(path)?;
            }
        }
        for (path, file) in &self.files {
            if let Some(original) = file {
                let now = current.files.get(path).and_then(Option::as_ref);
                if now != Some(original) {
                    original.restore(path, now)?;
                }
            }
        }
        if self.directory.is_none() && current.directory.is_some() {
            if let Some(dir) = self.source.directory() {
                fs::remove_dir(dir)?;
            }
        }
        Ok(())
    }
}

/// The manifest is written last. An incomplete directory cannot be mistaken
/// for a usable backup. File names are numeric, independent of the inputs.
pub(crate) fn backup<'a>(
    root: &Path,
    sources: impl Iterator<Item = (&'a Snapshot, Vec<PathBuf>)>,
) -> io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    DirBuilder::new().recursive(true).mode(0o700).create(root)?;
    let dir = root.join(format!("recovery-{}-{stamp}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&dir)?;
    let mut manifest = Vec::new();
    let mut index = 0;
    for (snapshot, destinations) in sources {
        if let Some(directory) = snapshot.source.directory() {
            writeln!(manifest, "directory {directory:?} {:?}", snapshot.directory)?;
        }
        for (path, original) in &snapshot.files {
            if let Some(file) = original {
                private_copy(&dir.join(index.to_string()), &file.bytes)?;
                writeln!(
                    manifest,
                    "{index} {path:?} {:?} {:?} label={:?}",
                    file.identity, file.modified, file.label
                )?;
                index += 1;
            } else {
                writeln!(manifest, "absent {path:?}")?;
            }
        }
        for path in destinations {
            if !snapshot.files.contains_key(&path) {
                writeln!(manifest, "absent {path:?}")?;
            }
        }
    }
    private_copy(&dir.join("manifest.partial"), &manifest)?;
    fs::rename(dir.join("manifest.partial"), dir.join("manifest"))?;
    File::open(&dir)?.sync_all()?;
    File::open(root)?.sync_all()?;
    Ok(dir)
}

fn private_copy(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    if fs::read(path)? != bytes {
        return Err(io::Error::other(format!(
            "Backup verification failed for {}",
            path.display()
        )));
    }
    Ok(())
}
