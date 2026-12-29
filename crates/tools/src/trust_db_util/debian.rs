// Copyright Concurrent Technologies Corporation 2026
// SPDX-License-Identifier: GPL-3.0-or-later

//! Build a private Debian snapshot. No row is published until the package
//! queries and all mandatory metadata checks have succeeded.
use super::Error;
use fapolicy_trust::{filter::parse::Decider, Trust};
use fapolicy_util::sha::{md5_digest, sha256_digest};
use std::collections::{BTreeMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Seek};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::process::Command;

pub(super) const SOURCE: u8 = 3;

// db-fsys:Files and Conffiles contain indented absolute paths, including
// spaces. Explicit boundaries distinguish the two lists and empty packages.
const FORMAT: &str = r"--showformat=${db:Status-Status}\t${binary:Package}\n${db-fsys:Files}\nConfig\n${Conffiles}\nEnd\n";

pub(super) fn collect(
    filter: &Decider,
    conffiles: bool,
    count: Option<usize>,
) -> Result<Vec<Trust>, Error> {
    import(filter, conffiles, count, |args| {
        let output = Command::new("dpkg-query")
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .map_err(Error::DpkgCommandFail)?;
        if !output.status.success() {
            return Err(Error::Dpkg(format!(
                "{} failed ({}): {}",
                args.join(" "),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(String::from_utf8(output.stdout)?)
    })
}

fn valid_hash(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn import(
    filter: &Decider,
    conffiles: bool,
    count: Option<usize>,
    mut query: impl FnMut(&[&str]) -> Result<String, Error>,
) -> Result<Vec<Trust>, Error> {
    if count == Some(0) {
        return Ok(Vec::new());
    }
    let inventory = query(&["--show", FORMAT])?;
    if inventory.is_empty() {
        return Err(Error::Dpkg("empty package listing".into()));
    }
    // A count limit may stop processing after the first package. Check the
    // end of the entire query before accepting even a partial snapshot.
    if !inventory.ends_with("\nEnd\n") {
        return Err(Error::Dpkg("incomplete package listing".into()));
    }
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut remaining = inventory.as_str();
    while !remaining.is_empty() {
        let (package, next) = remaining
            .split_once("\nEnd\n")
            .ok_or_else(|| Error::Dpkg("incomplete package listing".into()))?;
        remaining = next;
        let (header, data) = package
            .split_once('\n')
            .ok_or_else(|| Error::Dpkg("missing package files".into()))?;
        let (status, name) = header
            .split_once('\t')
            .filter(|(s, n)| {
                !s.is_empty()
                    && !n.is_empty()
                    && !n.starts_with('-')
                    && !n.contains(char::is_whitespace)
            })
            .ok_or_else(|| Error::Dpkg("malformed package header".into()))?;
        if status != "installed" {
            continue;
        }
        let (files, config) = data
            .split_once("\nConfig\n")
            .ok_or_else(|| Error::Dpkg(format!("{name}: missing metadata boundary")))?;
        let mut hashes = BTreeMap::new();
        let controls = query(&["--control-list", name])?;
        if !controls.is_empty() && !controls.ends_with('\n') {
            return Err(Error::Dpkg(format!("{name}: truncated control file list")));
        }
        if controls.lines().any(|line| line == "md5sums") {
            let sums = query(&["--control-show", name, "md5sums"])?;
            if !sums.is_empty() && !sums.ends_with('\n') {
                return Err(Error::Dpkg(format!("{name}: truncated md5sums")));
            }
            for (idx, line) in sums.lines().enumerate() {
                let (hash, path) = line
                    .split_once("  ")
                    .filter(|(hash, path)| {
                        valid_hash(hash) && !path.is_empty() && !path.starts_with('/')
                    })
                    .ok_or_else(|| {
                        Error::Dpkg(format!("{name}: malformed md5sums line {}", idx + 1))
                    })?;
                hashes.insert(format!("/{path}"), hash.to_owned());
            }
        }
        if conffiles {
            for line in config.lines() {
                // Obsolete and remove-on-upgrade entries end in a flag.
                if let Some((path, hash)) = line.trim_start().rsplit_once(' ') {
                    if valid_hash(hash) && path.starts_with('/') {
                        hashes
                            .entry(path.to_owned())
                            .or_insert_with(|| hash.to_owned());
                    }
                }
            }
        }
        // Only trust files that belong to this installed package. A checksum
        // from a different package or a removed file cannot be substituted.
        for path in files.lines().map(str::trim_start).filter(|p| !p.is_empty()) {
            if !path.starts_with('/') || path.split('/').any(|p| p == "..") {
                return Err(Error::Dpkg(format!(
                    "{name}: invalid package path {path:?}"
                )));
            }
            let Some(expected) = hashes.get(path) else {
                continue;
            };
            if !filter.try_check(path)? || seen.contains(path) {
                continue;
            }
            if let Some(record) = verified(path, expected)? {
                seen.insert(path);
                result.push(record);
                if count == Some(result.len()) {
                    return Ok(result);
                }
            }
        }
    }
    Ok(result)
}

fn verified(path: &str, expected: &str) -> Result<Option<Trust>, Error> {
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ELOOP) => {
            return Ok(None)
        }
        Err(e) => return Err(e.into()),
    };
    let before = file.metadata()?;
    if !before.is_file() {
        return Ok(None);
    }
    if !md5_digest(&file)?.eq_ignore_ascii_case(expected) {
        eprintln!("Skipping {path}: package checksum mismatch");
        return Ok(None);
    }
    file.rewind()?;
    let hash = sha256_digest(&file)?;
    let after = file.metadata()?;
    if (before.len(), before.ctime(), before.ctime_nsec())
        != (after.len(), after.ctime(), after.ctime_nsec())
    {
        return Err(Error::Dpkg(format!(
            "file changed during verification: {path}"
        )));
    }
    Ok(Some(Trust {
        path: path.to_owned(),
        size: after.len(),
        hash,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fapolicy_trust::filter::parse::decider;
    use std::fs;
    use std::os::unix::fs::symlink;
    use tempfile::tempdir;

    const ABC: &str = "900150983cd24fb0d6963f7d28e17f72";
    const SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn checks_package_ownership_filter_bytes_and_source() {
        let root = tempdir().unwrap();
        let p = root.path().display();
        for name in ["valid file", "excluded", "changed", "other", "gone"] {
            fs::write(root.path().join(name), b"abc").unwrap();
        }
        symlink("valid file", root.path().join("link")).unwrap();
        let inventory = format!(
            "installed\tapp:amd64\n {p}/valid file\n {p}/excluded\n {p}/changed\n {p}/link\n\nConfig\n\nEnd\n\
             installed\tsecond\n {p}/other\n\nConfig\n\nEnd\n\
             config-files\tremoved\n {p}/gone\n\nConfig\n\nEnd\n"
        );
        let filter = decider(&[&format!("+ {p}/"), " - excluded"]).unwrap();
        let rel = root.path().strip_prefix("/").unwrap().display();
        let sums = format!(
            "{ABC}  {rel}/valid file\n{ABC}  {rel}/excluded\n{ABC}  {rel}/link\n\
             {ABC}  {rel}/other\n{ABC}  {rel}/gone\n{0}  {rel}/changed\n",
            "0".repeat(32)
        );
        let records = import(&filter, false, None, |args| {
            Ok(match args {
                ["--show", FORMAT] => inventory.clone(),
                ["--control-list", "app:amd64"] => "preinst\nmd5sums\n".into(),
                ["--control-show", "app:amd64", "md5sums"] => sums.clone(),
                ["--control-list", "second"] => String::new(),
                _ => panic!("{args:?}"),
            })
        })
        .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].path, format!("{p}/valid file"));
        assert_eq!(records[0].hash, SHA256);
        assert_eq!(records[0].size, 3);
        let db = tempdir().unwrap();
        let env = super::super::open_scratch(db.path(), root.path()).unwrap();
        super::super::initialize(&env, false, SOURCE, &records).unwrap();
        drop(env);
        let mut data = Vec::new();
        super::super::dump(
            super::super::DumpDbOpts { outfile: None },
            db.path(),
            &mut data,
        )
        .unwrap();
        assert!(String::from_utf8(data)
            .unwrap()
            .contains(&format!("3 {p}/valid file 3 {SHA256}")));
    }

    #[test]
    fn conffile_metadata_requires_an_explicit_matching_target() {
        let root = tempdir().unwrap();
        let p = root.path().display();
        for name in ["conf file", "old", "remove", "bad", "priority"] {
            fs::write(root.path().join(name), b"abc").unwrap();
        }
        let inventory = format!("installed\tapp\n {p}/conf file\n {p}/old\n {p}/remove\n {p}/bad\n {p}/priority\n\nConfig\n {p}/conf file {ABC}\n {p}/old {ABC} obsolete\n {p}/remove {ABC} remove-on-upgrade\n {p}/bad invalid\n {p}/priority {ABC}\nEnd\n");
        let filter = decider(&["+ /"]).unwrap();
        let query = |args: &[&str]| {
            Ok(match args {
                ["--show", FORMAT] => inventory.clone(),
                ["--control-list", "app"] => "md5sums\n".into(),
                ["--control-show", "app", "md5sums"] => format!(
                    "{}  {}/priority\n",
                    "0".repeat(32),
                    root.path().strip_prefix("/").unwrap().display()
                ),
                _ => panic!(),
            })
        };
        assert!(import(&filter, false, None, query).unwrap().is_empty());
        let records = import(&filter, true, None, query).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].path, format!("{p}/conf file"));
        assert!(import(&filter, true, Some(0), query).unwrap().is_empty());
    }

    #[test]
    fn count_limit_cannot_hide_a_truncated_final_package() {
        let root = tempdir().unwrap();
        let file = root.path().join("config");
        fs::write(&file, b"abc").unwrap();
        let path = file.display();
        let filter = decider(&["+ /"]).unwrap();
        let run = |tail: &str| {
            import(&filter, true, Some(1), |args| match args {
                ["--show", FORMAT] => Ok(format!(
                    "installed\tfirst\n {path}\n\nConfig\n {path} {ABC}\nEnd\n{tail}"
                )),
                ["--control-list", "first"] => Ok(String::new()),
                _ => panic!("{args:?}"),
            })
        };
        assert_eq!(run("").unwrap().len(), 1);
        assert!(run("installed\tsecond\n").is_err());
    }

    #[test]
    fn incomplete_inventory_control_data_or_query_failure_aborts() {
        let filter = decider(&["+ /"]).unwrap();
        for input in ["", "installed\tbroken\n", "bad\n\nConfig\n\nEnd\n"] {
            assert!(import(&filter, false, None, |_| Ok(input.into())).is_err());
        }
        for bad in [
            None,
            Some("bad row\n"),
            Some("900150983cd24fb0d6963f7d28e17f72  app"),
        ] {
            assert!(import(&filter, false, None, |args| match args {
                ["--show", FORMAT] => Ok("installed\tapp\n /app\n\nConfig\n\nEnd\n".into()),
                ["--control-list", "app"] => Ok("md5sums\n".into()),
                _ => bad
                    .map(String::from)
                    .ok_or_else(|| Error::Dpkg("query failed".into())),
            })
            .is_err());
        }
    }
}
