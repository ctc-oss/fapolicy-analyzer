/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Check the proposed bytes, never the still-installed copy. Run on a worker.
use super::{Operation, Output, Runner, SystemRunner};
use std::io::{self, Write};

fn verify(output: Output, name: &str) -> io::Result<()> {
    if output.status.success() {
        return Ok(());
    }
    // Bound the diagnostic shown in GTK independently of the runner's
    // stream limits. Preserve line numbers at the start of parser messages.
    let reason = if output.stderr.is_empty() {
        output.stdout
    } else {
        output.stderr
    };
    let detail = String::from_utf8_lossy(&reason);
    let detail: String = detail.trim().chars().take(1024).collect();
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("fapolicyd-cli {name} ({}): {detail}", output.status),
    ))
}

fn unavailable(runner: &impl Runner, option: &str) -> io::Result<Option<String>> {
    let output = match runner.run(Operation::CliHelp) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Some(format!(
                "Native {option} unavailable: fapolicyd-cli is missing"
            )));
        }
        other => other?,
    };
    let options = std::str::from_utf8(&output.stdout)
        .ok()
        .and_then(crate::version::options);
    verify(output, "--help")?;
    let flags = options.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Unrecognized fapolicyd-cli help output",
        )
    })?;
    Ok((!flags.contains(option))
        .then(|| format!("Installed fapolicyd-cli does not support {option}")))
}

/// A reason is returned only when the checker is absent or the installed
/// CLI lacks this operation. Refusals and execution failures are errors.
pub fn check_rules_candidate(bytes: &[u8]) -> io::Result<Option<String>> {
    rules(&SystemRunner::default(), bytes)
}

fn rules(runner: &impl Runner, bytes: &[u8]) -> io::Result<Option<String>> {
    if bytes.contains(&0)
        || !bytes.split(|&b| b == b'\n').any(|line| {
            !matches!(
                line.iter().find(|b| !b.is_ascii_whitespace()),
                None | Some(b'#' | b'%')
            )
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Empty policy or embedded NUL",
        ));
    }
    if let Some(reason) = unavailable(runner, "--check-rules")? {
        return Ok(Some(reason));
    }
    // Private 0600 file with an absolute path, independent of the caller's
    // working directory. Keep the handle alive through the bounded call.
    let mut candidate = tempfile::NamedTempFile::new_in("/tmp")?;
    candidate.write_all(bytes)?;
    let result = runner.run(Operation::CheckRules {
        path: candidate.path().to_owned(),
        lint: false,
    })?;
    verify(result, "--check-rules")?;
    Ok(None)
}

/// fapolicyd-cli --check-config accepts no path. Expose only the proposed
/// bytes at its fixed path in the checker child. The parent and service keep
/// their original mounts. A failed setup must never check the installed file.
pub fn check_config_candidate(bytes: &[u8]) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::process::CommandExt;

    if bytes.is_empty() || bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Empty configuration or embedded NUL",
        ));
    }
    let runner = SystemRunner::default();
    if let Some(reason) = unavailable(&runner, "--check-config")? {
        return Err(io::Error::new(io::ErrorKind::Unsupported, reason));
    }
    let mut file = tempfile::NamedTempFile::new_in("/tmp")?;
    file.write_all(bytes)?;
    let from = CString::new(file.path().as_os_str().as_encoded_bytes())?;
    let to = CString::new(crate::fapolicyd::CONFIG_FILE_PATH)?;
    let op = Operation::CheckConfig;
    let mut command = op.command()?;
    // SAFETY: all strings and storage are prepared before fork. Only Linux
    // syscalls and raw OS error capture are used between fork and exec.
    unsafe {
        command.pre_exec(move || {
            let null = std::ptr::null();
            if libc::unshare(libc::CLONE_NEWNS) != 0
                || libc::mount(
                    null,
                    c"/".as_ptr(),
                    null,
                    libc::MS_REC | libc::MS_PRIVATE,
                    null.cast(),
                ) != 0
                || libc::mount(from.as_ptr(), to.as_ptr(), null, libc::MS_BIND, null.cast()) != 0
                || libc::mount(
                    null,
                    to.as_ptr(),
                    null,
                    libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY,
                    null.cast(),
                ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let result = runner.execute(command, op).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("Cannot check the proposed configuration in a private mount namespace: {e}"),
        )
    })?;
    verify(result, "--check-config")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_config_never_reaches_the_host_checker() {
        for bytes in [b"".as_slice(), b"permissive = 0\0ignored"] {
            assert_eq!(
                check_config_candidate(bytes).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    use std::cell::RefCell;
    use std::os::unix::{fs::PermissionsExt, process::ExitStatusExt};

    const POLICY: &[u8] = b"# Example\n\nallow perm=open all : all";
    const HELP: &[u8] = b"Fapolicyd CLI Tool\n--help\n--check-rules [path]\n";

    struct Fake<'a> {
        help: &'a [u8],
        code: i32,
        seen: RefCell<Option<std::path::PathBuf>>,
    }
    impl Runner for Fake<'_> {
        fn run(&self, operation: Operation) -> io::Result<Output> {
            let (code, text) = match &operation {
                Operation::CliHelp => (0, self.help),
                Operation::CheckRules { path, lint: false } => {
                    self.seen.replace(Some(path.clone()));
                    assert!(path.is_absolute());
                    assert_eq!(std::fs::metadata(path)?.permissions().mode() & 0o077, 0);
                    assert_eq!(std::fs::read(path)?, POLICY);
                    if self.code < 0 {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    (self.code, &[][..])
                }
                _ => panic!("unexpected probe {operation:?}"),
            };
            Ok(Output {
                operation,
                status: std::process::ExitStatus::from_raw(code << 8),
                stdout: text.to_vec(),
                stderr: b"Rejected at line 3".to_vec(),
            })
        }
    }

    #[test]
    fn exact_private_bytes_and_cleanup_even_on_failure() {
        for code in [0, 5, -1] {
            let runner = Fake {
                help: HELP,
                code,
                seen: RefCell::default(),
            };
            let result = rules(&runner, POLICY);
            match code {
                0 => assert_eq!(result.unwrap(), None),
                5 => assert!(result.unwrap_err().to_string().contains("line 3")),
                _ => assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut),
            }
            assert!(!runner.seen.into_inner().unwrap().exists());
        }
    }

    #[test]
    fn unsupported_is_distinct_from_invalid_and_detection_failure() {
        let mut runner = Fake {
            help: b"Fapolicyd CLI Tool\n--help\n",
            code: 0,
            seen: RefCell::default(),
        };
        assert!(rules(&runner, POLICY)
            .unwrap()
            .unwrap()
            .contains("--check-rules"));
        for input in [&b""[..], b" # empty\n%set=one", b"allow\0deny"] {
            assert!(rules(&runner, input).is_err());
        }
        runner.help = b"";
        assert!(rules(&runner, POLICY).is_err());
        assert!(runner.seen.into_inner().is_none());
    }
}
