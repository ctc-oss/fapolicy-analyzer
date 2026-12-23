/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::error::Error;
use crate::error::Error::MalformedFileMarker;
use crate::load::RuleFrom::{Disk, Mem};
use crate::parser::marker;
use crate::parser::parse::StrTrace;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::{fs, io};

pub(crate) type RuleSource = (PathBuf, String);

pub(crate) enum RuleFrom {
    Disk(PathBuf),
    Mem(String),
}

pub fn rules_from_disk(path: &str) -> Result<Vec<RuleSource>, Error> {
    rules_from(Disk(PathBuf::from(path)))
}

pub(crate) fn rules_from(src: RuleFrom) -> Result<Vec<RuleSource>, Error> {
    let r = match src {
        Disk(path) if path.is_dir() => rules_dir(&path)?,
        Disk(path) => rules_file(path)?,
        Mem(txt) => rules_text(txt)?,
    };
    Ok(r)
}

fn rules_file(path: PathBuf) -> Result<Vec<RuleSource>, io::Error> {
    let reader = File::open(&path).map(BufReader::new)?;
    reader
        .lines()
        .map(|line| line.map(|s| (path.clone(), s)))
        .collect()
}

pub fn read_sorted_d_files(from: &Path) -> Result<Vec<PathBuf>, io::Error> {
    let mut d_files = Vec::new();
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        if path.display().to_string().ends_with(".rules") && path.metadata()?.is_file() {
            d_files.push(path);
        }
    }

    d_files.sort_by_key(|p| p.display().to_string());

    Ok(d_files)
}

fn rules_dir(rules_source_path: &Path) -> Result<Vec<RuleSource>, io::Error> {
    let mut lines = Vec::new();
    for path in read_sorted_d_files(rules_source_path)? {
        lines.extend(rules_file(path)?);
    }
    Ok(lines)
}

fn rules_text(rules_text: String) -> Result<Vec<RuleSource>, Error> {
    let mut origin: Option<PathBuf> = Some(PathBuf::from("00-analyzer.rules"));
    let mut lines = vec![];
    for (num, line) in rules_text.split('\n').map(|s| s.trim()).enumerate() {
        match marker::parse(StrTrace::new(line)) {
            Ok((rest, v)) if rest.current.is_empty() => origin = Some(v),
            _ if line.starts_with('[') || line.ends_with(']') => {
                // todo;; could improve the introspection of the parse error here to improve
                //        the trace that is reported; the marker parser could also be reviewed
                return Err(MalformedFileMarker(num + 1, line.trim().to_string()));
            }
            _ => {
                let r = origin
                    .as_ref()
                    .map(|p| (p.clone(), line.to_string()))
                    .unwrap();
                lines.push(r);
            }
        };
    }

    // todo;; split the
    Ok(lines)
}

#[cfg(test)]
mod test {
    use crate::error;
    use crate::load::{rules_from_disk, rules_text};
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn to_map(txt: &str) -> Result<HashMap<PathBuf, Vec<String>>, error::Error> {
        let mut mapped: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for (p, r) in rules_text(txt.to_string())? {
            if !mapped.contains_key(&p) {
                mapped.insert(p.clone(), vec![]);
            }
            mapped.get_mut(&p).unwrap().push(r.clone());
        }
        Ok(mapped)
    }

    #[test]
    fn read_errors_reject_file_and_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.rules");
        std::fs::write(&path, b"allow perm=any all : all\n\xff\n").unwrap();
        for source in [path.as_path(), dir.path()] {
            assert!(matches!(
                rules_from_disk(source.to_str().unwrap()),
                Err(error::Error::FileIoError(_))
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_fragment_metadata_rejects_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("missing", dir.path().join("broken.rules")).unwrap();
        assert!(matches!(
            rules_from_disk(dir.path().to_str().unwrap()),
            Err(error::Error::FileIoError(_))
        ));
    }

    #[test]
    fn partial_file_marker_is_rejected() {
        assert!(matches!(
            rules_text("[foo.rules] allow perm=any all : all".to_string()),
            Err(error::Error::MalformedFileMarker(1, _))
        ));
    }

    #[test]
    fn text_single() -> Result<(), error::Error> {
        let txt = r#"
        [foo.rules]
        allow perm=any all : all"#;
        let r = to_map(txt)?;
        assert!(r.contains_key(&PathBuf::from("foo.rules")));
        Ok(())
    }

    #[test]
    fn text_multi_file() -> Result<(), error::Error> {
        let txt = r#"
        [foo.rules]
        allow perm=any all : all
        [bar.rules]
        allow perm=any all : all"#;
        let r = to_map(txt)?;
        assert!(r.contains_key(&PathBuf::from("foo.rules")));
        assert!(r.contains_key(&PathBuf::from("bar.rules")));
        Ok(())
    }

    #[test]
    fn text_empty_file() -> Result<(), error::Error> {
        let txt = r#"
        [foo.rules]
        [bar.rules]
        allow perm=any all : all"#;
        let r = to_map(txt)?;
        assert!(!r.contains_key(&PathBuf::from("foo.rules")));
        assert!(r.contains_key(&PathBuf::from("bar.rules")));
        Ok(())
    }
}
