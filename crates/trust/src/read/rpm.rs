/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::io;
use std::path::Path;
use std::process::{Command, Output};

use fapolicy_util::rpm::Error::{ReadRpmDumpFailed, RpmDumpFailed};

use crate::error::Error;
use crate::filter::parse::Decider;
use crate::stat::Algorithm;
use crate::Trust;

/// Compatibility entry point for callers without a selected filter.
pub fn rpm_trust(rpmdb: &Path) -> Result<Vec<Trust>, Error> {
    records(
        query(rpmdb)?,
        |path| Ok(crate::load::keep_entry(path)),
        false,
    )
}

/// Reconstruct package records using the same filter as the target.
pub fn rpm_trust_with_filter(
    rpmdb: &Path,
    filter: &Decider,
    sha256_only: bool,
) -> Result<Vec<Trust>, Error> {
    records(query(rpmdb)?, |path| filter.try_check(path), sha256_only)
}

// --dump omits verification flags and several file attributes. Put the
// filename last so spaces and tabs in package paths round-trip.
const FORMAT: &str = r"[%{FILEMODES}\t%{FILEFLAGS}\t%{FILEVERIFYFLAGS}\t%{LONGFILESIZES}\t%{FILEDIGESTS}\t%{FILENAMES}\n]";

fn query(rpmdb: &Path) -> Result<Output, Error> {
    if !rpmdb.is_dir() {
        return Err(Error::MetaError(format!(
            "Missing RPM database directory {}",
            rpmdb.display()
        )));
    }
    Ok(Command::new("rpm")
        .args(["-qa", "--dbpath"])
        .arg(rpmdb)
        .args(["--qf", FORMAT])
        .output()
        .map_err(RpmDumpFailed)?)
}

// Numeric bits from rpm/rpmfiles.h, shared by RPM 4 and 6.
const CONFIG: u32 = 1 | 8 | 16; // CONFIG, MISSINGOK, NOREPLACE
const DOC: u32 = 2 | 64 | 128 | 256 | 2048; // DOC, GHOST, LICENSE, README, PUBKEY
const VERIFY_DIGEST: u32 = 1;

fn records(
    output: Output,
    include: impl Fn(&str) -> io::Result<bool>,
    sha256_only: bool,
) -> Result<Vec<Trust>, Error> {
    if !output.status.success() {
        return Err(RpmDumpFailed(io::Error::other(format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )))
        .into());
    }
    let text = String::from_utf8(output.stdout).map_err(|_| ReadRpmDumpFailed)?;
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(Error::MetaError("Truncated RPM query output".into()));
    }
    let mut entries = Vec::new();
    for (index, row) in text.split_terminator('\n').enumerate() {
        let invalid = || Error::MetaError(format!("Malformed RPM query row {}", index + 1));
        let mut fields = row.splitn(6, '\t');
        let mode: u16 = fields
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)?;
        let flags: u32 = fields
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)?;
        let verify: u32 = fields
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)?;
        let size: u64 = fields
            .next()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)?;
        let digest = fields.next().ok_or_else(invalid)?;
        let path = fields
            .next()
            .filter(|p| p.starts_with('/') && !p.contains('\0'))
            .ok_or_else(invalid)?;
        if mode & 0o170000 != 0o100000
            || flags & (CONFIG | DOC) != 0
            || verify & VERIFY_DIGEST == 0
            || !include(path)?
            || digest.is_empty()
            || digest.bytes().all(|v| v == b'0')
        {
            continue;
        }
        Algorithm::identify(digest, false).map_err(|_| invalid())?;
        if !sha256_only || digest.len() >= 64 {
            entries.push(Trust::new(path, size, &digest.to_ascii_lowercase()));
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    fn output(rows: &str) -> Output {
        Output {
            stdout: rows.as_bytes().to_vec(),
            stderr: vec![],
            status: ExitStatus::from_raw(0),
        }
    }

    fn row(path: &str, width: usize) -> String {
        format!(
            "33261\t0\t4294967295\t4294967296\t{}\t{path}\n",
            "A".repeat(width)
        )
    }

    #[test]
    fn excludes_package_attributes_and_unverified_or_absent_digests() {
        let valid = row("/bin/my app\t2", 64);
        let mut query = String::new();
        for flags in [1, 2, 8, 16, 64, 128, 256, 2048, 2048 | 4096] {
            query.push_str(&valid.replacen("\t0\t", &format!("\t{flags}\t"), 1));
        }
        query.push_str(&valid.replace("4294967295", "4294967294"));
        query.push_str(&valid.replace("33261", "16877"));
        query.push_str(&valid.replace("33261", "41471"));
        query.push_str(&valid.replace('A', "0"));
        query.push_str(&row("/bin/empty", 0));
        query.push_str(&valid.replace("\t0\t", "\t4096\t"));
        let result = records(output(&query), |_| Ok(true), false).unwrap();
        assert_eq!(
            result,
            [Trust::new("/bin/my app\t2", 4294967296, &"a".repeat(64))]
        );
    }

    #[test]
    fn respects_filter_and_minimum_digest_strength() {
        let db = [
            row("/lib/md5", 32),
            row("/lib/sha1", 40),
            row("/lib/sha256", 64),
            row("/lib/sha512", 128),
            row("/bin/other", 64),
        ]
        .concat();
        let filter = crate::filter::parse::decider(&["+ /lib/"]).unwrap();
        let allowed = |p: &str| filter.try_check(p);
        let all = records(output(&db), allowed, false).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(records(output(&db), allowed, true).unwrap(), &all[2..]);
    }

    #[test]
    fn compatibility_entry_point_keeps_legacy_path_choices() {
        let query = [
            row("/usr/share/foo.py", 64),
            row("/usr/share/foo.exe", 64),
            row("/usr/share/libexec/tool", 64),
            row("/usr/include/test.h", 64),
            row("/bin/hostname", 64),
        ]
        .concat();
        let rows = records(output(&query), |p| Ok(crate::load::keep_entry(p)), false).unwrap();
        let paths: Vec<_> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/usr/share/foo.py",
                "/usr/share/libexec/tool",
                "/bin/hostname"
            ]
        );
    }

    #[test]
    fn failed_query_and_invalid_utf8_discard_complete_prefix() {
        let first = row("/usr/bin/tool", 64);
        let mut failed = output(&first);
        failed.status = ExitStatus::from_raw(1 << 8);
        assert!(records(failed, |_| Ok(true), false).is_err());
        let mut invalid = output(&first);
        invalid.stdout.push(0xff);
        assert!(records(invalid, |_| Ok(true), false).is_err());
    }

    #[test]
    fn malformed_or_truncated_query_discards_complete_prefix() {
        let first = row("/usr/bin/tool", 64);
        for bad in [
            "bad\n".to_string(),
            row("/a", 42),
            first.replace('A', "g"),
            first.replace("4294967296", "18446744073709551616"),
            row("relative", 64),
        ] {
            let error =
                records(output(&format!("{first}{bad}{first}")), |_| Ok(true), false).unwrap_err();
            assert!(error.to_string().contains("row 2"));
        }
        assert!(records(output(first.trim_end()), |_| Ok(true), false).is_err());
    }

    #[test]
    fn filter_error_discards_complete_prefix() {
        let first = row("/usr/bin/tool", 64);
        let failing = |p: &str| {
            if p == "/fail" {
                Err(io::Error::other("filter"))
            } else {
                Ok(true)
            }
        };
        assert!(records(output(&(first + &row("/fail", 64))), failing, false).is_err());
    }
}
