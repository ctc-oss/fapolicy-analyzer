/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

//! Stage only reviewed edits. Publish the compiled output last so the
//! daemon can always open either the previous policy or the checked one.
use super::{unsafe_path, Original, Snapshot, Source};
use fapolicy_rules::db::DB;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

struct Edit {
    path: PathBuf,
    staged: NamedTempFile,
    expected: Original,
    before: bool,
    after: bool,
}

#[derive(Default)]
pub(crate) struct StagedRules(Vec<Edit>);

impl Snapshot {
    /// Determine the effective output without following links or treating a
    /// generated file with no fragments as an editable source directory.
    pub fn rule_target(&self, db: &DB) -> io::Result<PathBuf> {
        let primary = self.source.primary()?;
        if let Source::Rules(dir) = &self.source {
            let legacy = primary.with_file_name("fapolicyd.rules");
            if self.files[&legacy].is_some() {
                if self.files.keys().any(|p| p.starts_with(dir)) {
                    return Err(io::Error::other(
                        "Conflicting fapolicyd.rules and rules.d policies",
                    ));
                }
                if !db.is_legacy() {
                    return Err(io::Error::other(
                        "Legacy policy changed. Reload before deploying.",
                    ));
                }
                return Ok(legacy);
            }
            if !self.files.keys().any(|p| p.starts_with(dir)) && self.files[&primary].is_some() {
                return Err(io::Error::other(
                    "No source fragments. Leaving compiled.rules untouched.",
                ));
            }
        }
        if db.installed_path() != primary {
            return Err(io::Error::other(
                "Rule target changed. Reload before deploying.",
            ));
        }
        Ok(primary)
    }

    pub fn verify_rules(&self, db: &DB, checked: Option<&[u8]>) -> io::Result<()> {
        let target = self.rule_target(db)?;
        if self.files[&target].as_ref().map(|f| f.bytes.as_slice()) != checked {
            return Err(io::Error::other(
                "Published policy differs from the checked candidate",
            ));
        }
        Ok(())
    }

    pub fn stage_rules(
        &self,
        db: &DB,
        checked: &[u8],
        prior: Option<&Self>,
        active: bool,
    ) -> io::Result<StagedRules> {
        let target = self.rule_target(db)?;
        let mut edits = StagedRules::default();
        let mut stage = |path: &Path, bytes: Option<&[u8]>| -> io::Result<()> {
            let original = self.files.get(path).and_then(Option::as_ref);
            let restored = prior
                .and_then(|p| p.files.get(path))
                .and_then(Option::as_ref);
            if let Some(file) = restored {
                if Some(file.bytes.as_slice()) != bytes {
                    return Err(io::Error::other(format!(
                        "Rollback bytes differ from the validated policy: {}",
                        path.display()
                    )));
                }
            }
            if original.map(|f| f.bytes.as_slice()) == bytes {
                return Ok(());
            }
            if original.is_some() {
                check_attributes(path)?;
            }
            let mut staged =
                NamedTempFile::new_in(path.parent().ok_or_else(|| unsafe_path(path))?)?;
            if let Some(body) = bytes {
                staged.write_all(body)?;
                let file = staged.as_file();
                if let Some(attrs) = restored.or(original) {
                    attrs.copy_attributes(file)?;
                }
                if let Some(original) = restored {
                    file.set_modified(original.modified)?;
                }
                file.sync_all()?;
            }
            let expected =
                Original::read(staged.path())?.ok_or_else(|| unsafe_path(staged.path()))?;
            if expected.bytes != bytes.unwrap_or_default() {
                return Err(io::Error::other("Rule staging verification failed"));
            }
            edits.0.push(Edit {
                path: path.to_owned(),
                expected,
                staged,
                before: original.is_some(),
                after: bytes.is_some(),
            });
            Ok(())
        };
        if let Source::Rules(dir) = &self.source {
            if !db.is_legacy() {
                for (name, text) in db.source_files() {
                    stage(&dir.join(name), Some(text.as_bytes()))?;
                }
                for path in self.files.keys().filter(|path| path.starts_with(dir)) {
                    if !db
                        .source_files()
                        .iter()
                        .any(|(name, _)| dir.join(name) == *path)
                    {
                        stage(path, None)?;
                    }
                }
            }
        }
        // Restore the original absence of generated output when rolling
        // back offline. An active service will run fagenrules on restart.
        let absent = !active && prior.is_some_and(|p| matches!(p.files.get(&target), Some(None)));
        stage(&target, (!absent).then_some(checked))?;
        Ok(edits)
    }
}

// Avoid silently dropping ACLs, security attributes or user metadata that
// the snapshot does not know how to restore.
fn check_attributes(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let mut names = vec![0u8; 65536];
    // SAFETY: the descriptor and writable byte buffer both live through this call.
    let n = unsafe { libc::flistxattr(file.as_raw_fd(), names.as_mut_ptr().cast(), names.len()) };
    if n < 0 {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(libc::EOPNOTSUPP) {
            Ok(())
        } else {
            Err(e)
        };
    }
    if names[..n as usize]
        .split(|b| *b == 0)
        .any(|name| !name.is_empty() && name != b"security.selinux")
    {
        return Err(io::Error::other(format!(
            "Unsupported extended attributes on {}",
            path.display()
        )));
    }
    Ok(())
}

impl Edit {
    fn switch(&self, reverse: bool) -> io::Result<()> {
        let (old, new) = if reverse {
            (self.after, self.before)
        } else {
            (self.before, self.after)
        };
        let temp = self.staged.path();
        if !reverse && Original::read(temp)?.as_ref() != Some(&self.expected) {
            return Err(io::Error::other(
                "Staged rule file changed before publication",
            ));
        }
        if !new {
            return fs::rename(&self.path, temp);
        }
        let cpath = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| unsafe_path(p));
        let from = cpath(temp)?;
        let to = cpath(&self.path)?;
        // An exchange keeps the previous file intact at our private
        // temporary name until the whole change has succeeded.
        let flags = if old {
            libc::RENAME_EXCHANGE
        } else {
            libc::RENAME_NOREPLACE
        };
        // SAFETY: both C strings live throughout renameat2.
        let rc = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                flags,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    fn sync(&self) -> io::Result<()> {
        File::open(self.path.parent().unwrap())?.sync_all()
    }
}

impl StagedRules {
    pub fn publish(self) -> io::Result<()> {
        let mut count = 0;
        for edit in &self.0 {
            let result = edit.switch(false).and_then(|()| {
                count += 1;
                edit.sync()
            });
            if let Err(e) = result {
                for applied in self.0[..count].iter().rev() {
                    applied
                        .switch(true)
                        .and_then(|()| applied.sync())
                        .map_err(|restore| {
                            io::Error::other(format!(
                                "{e}. Could not restore {}: {restore}",
                                applied.path.display()
                            ))
                        })?;
                }
                return Err(e);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_rules::read::{deserialize_rules_db, load_rules_db};

    #[test]
    fn final_rename_failure_reverses_edits_additions_and_removals() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("rules.d");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.rules"), "allow perm=any all : all\n").unwrap();
        fs::write(dir.join("b.rules"), "allow perm=open all : all\n").unwrap();
        let base = load_rules_db(dir.to_str().unwrap()).unwrap();
        fs::write(root.path().join("compiled.rules"), base.compiled().unwrap()).unwrap();
        let before = Source::Rules(dir).read().unwrap();
        let mut db = deserialize_rules_db(
            "[a.rules]\ndeny perm=any all : all\n[c.rules]\ndeny perm=open all : all\n",
        )
        .unwrap();
        db.inherit_target(&base);
        let staged = before
            .stage_rules(&db, &db.compiled().unwrap(), None, true)
            .unwrap();
        assert_eq!(staged.0.len(), 4);
        fs::remove_file(staged.0.last().unwrap().staged.path()).unwrap();
        assert!(staged.publish().is_err());
        before.check().unwrap();
    }
}
