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

//! File and terminal output have independent verbosity. The preview owns a
//! separate file so it can run beside the Python application.

use std::fs::{DirBuilder, File, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use env_logger::{Builder, Logger, Target, WriteStyle};
use log::{Log, Metadata, Record};
use rustix::fs::{open, openat, Mode, OFlags};

use crate::{cli::Options, privilege};

const LOG_NAME: &str = "fapolicy-analyzer-gui.log";

#[cfg(feature = "xdg")]
fn directory() -> PathBuf {
    // Same XDG state directory as app::cfg::log_dir, including non-UTF-8
    // paths. The backend's String conversion assumes valid UTF-8.
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| gtk::glib::home_dir().join(".local/state"))
        .join(fapolicy_app::cfg::PROJECT_NAME)
}

#[cfg(not(feature = "xdg"))]
fn directory() -> PathBuf {
    fapolicy_app::cfg::log_dir().into()
}

/// Pin the parent before opening the file. No truncation or chmod until the
/// open descriptor has passed every check. Do not change the process umask.
fn open_log(dir: &Path, packaged: bool, uid: u32) -> io::Result<File> {
    if !dir.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "relative log directory",
        ));
    }
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let flags = OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let parent = File::from(open(
        dir,
        flags | OFlags::DIRECTORY | OFlags::RDONLY,
        Mode::empty(),
    )?);
    let meta = parent.metadata()?;
    if meta.uid() != uid || meta.mode() & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe log directory",
        ));
    }
    let write = flags | OFlags::WRONLY | OFlags::NONBLOCK | OFlags::NOCTTY;
    let (fd, created) = match openat(
        &parent,
        LOG_NAME,
        write | OFlags::CREATE | OFlags::EXCL,
        Mode::RUSR | Mode::WUSR,
    ) {
        Ok(fd) => (fd, true),
        Err(rustix::io::Errno::EXIST) => (openat(&parent, LOG_NAME, write, Mode::empty())?, false),
        Err(e) => return Err(e.into()),
    };
    let file = File::from(fd);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe analyzer log file",
        ));
    }
    let limit = if packaged { 0o640 } else { 0o600 };
    let mode = if created { limit } else { meta.mode() & limit };
    if meta.mode() & 0o7777 != mode {
        file.set_permissions(Permissions::from_mode(mode))?;
    }
    file.set_len(0)?;
    Ok(file)
}

struct Outputs {
    terminal: Logger,
    file: Option<Logger>,
}

impl Log for Outputs {
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        self.terminal.enabled(meta) || self.file.as_ref().is_some_and(|file| file.enabled(meta))
    }

    fn log(&self, record: &Record<'_>) {
        self.terminal.log(record);
        if let Some(file) = &self.file {
            file.log(record);
        }
    }

    fn flush(&self) {
        self.terminal.flush();
        if let Some(file) = &self.file {
            file.flush();
        }
    }
}

/// Called only after display initialization. A configuration error must
/// never redirect a privileged log to a shared temporary directory.
pub(crate) fn init(options: &Options) {
    let terminal = Builder::new()
        .filter_level(options.log_filter())
        .parse_default_env()
        .build();
    let dir = directory();
    let opened = privilege::effective_uid()
        .ok_or_else(|| io::Error::other("unknown effective uid"))
        .and_then(|uid| open_log(&dir, !cfg!(feature = "xdg"), uid));
    let file = match opened {
        Ok(file) => Some(
            Builder::new()
                .filter_level(options.file_filter())
                .target(Target::Pipe(Box::new(file)))
                .write_style(WriteStyle::Never)
                .build(),
        ),
        Err(err) => {
            eprintln!(
                "fapolicy-analyzer: cannot open {}: {err}",
                dir.join(LOG_NAME).display()
            );
            None
        }
    };
    let level = file
        .as_ref()
        .map_or(terminal.filter(), |f| terminal.filter().max(f.filter()));
    if log::set_boxed_logger(Box::new(Outputs { terminal, file })).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::{fs::symlink, net::UnixListener};

    fn uid() -> u32 {
        privilege::effective_uid().unwrap()
    }

    #[test]
    fn log_modes_and_truncation_preserve_private_files() {
        for (packaged, mode) in [(true, 0o640), (false, 0o600)] {
            let tmp = tempfile::tempdir().unwrap();
            let parent = tmp.path().join("logs");
            let path = parent.join(LOG_NAME);
            let old = parent.join("fapolicy-analyzer.log");
            open_log(&parent, packaged, uid()).unwrap();
            assert_eq!(parent.metadata().unwrap().mode() & 0o7777, 0o700);
            assert_eq!(path.metadata().unwrap().mode() & 0o7777, mode);
            fs::write(&old, "existing python log").unwrap();
            for previous in [0o600, 0o640, 0o644, 0o700] {
                fs::write(&path, "old").unwrap();
                fs::set_permissions(&path, Permissions::from_mode(previous)).unwrap();
                let info = open_log(&parent, packaged, uid())
                    .unwrap()
                    .metadata()
                    .unwrap();
                assert_eq!(info.len(), 0);
                assert_eq!(info.mode() & 0o7777, previous & mode);
                assert_eq!(fs::read_to_string(&old).unwrap(), "existing python log");
            }
        }
    }

    #[test]
    fn links_and_special_files_are_never_truncated() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("unrelated");
        let path = tmp.path().join(LOG_NAME);
        fs::write(&target, "preserve").unwrap();
        fs::set_permissions(&target, Permissions::from_mode(0o644)).unwrap();
        for link in [
            symlink::<&PathBuf, &PathBuf>,
            fs::hard_link::<&PathBuf, &PathBuf>,
        ] {
            link(&target, &path).unwrap();
            assert!(open_log(tmp.path(), true, uid()).is_err());
            assert_eq!(fs::read_to_string(&target).unwrap(), "preserve");
            assert_eq!(target.metadata().unwrap().mode() & 0o7777, 0o644);
            fs::remove_file(&path).unwrap();
        }
        let _socket = UnixListener::bind(&path).unwrap();
        assert!(open_log(tmp.path(), false, uid()).is_err());
    }

    #[test]
    fn reject_untrusted_parent_before_creating_log() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("link");
        symlink(tmp.path(), &link).unwrap();
        assert!(open_log(&link, false, uid()).is_err());
        assert!(open_log(tmp.path(), false, uid() ^ 1).is_err());
        fs::set_permissions(tmp.path(), Permissions::from_mode(0o777)).unwrap();
        assert!(open_log(tmp.path(), false, uid()).is_err());
        assert!(!tmp.path().join(LOG_NAME).exists());
    }
}
