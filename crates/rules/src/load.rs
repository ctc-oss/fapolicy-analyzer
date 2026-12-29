/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::document::Document;
use crate::error::Error;
use crate::error::Error::MalformedFileMarker;
use crate::parser::marker;
use crate::parser::parse::StrTrace;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::{fs, io};

pub(crate) type RuleSource = (PathBuf, String);

pub fn rules_from_disk(path: &str) -> Result<Vec<RuleSource>, Error> {
    let doc = from_disk(Path::new(path))?;
    let mut lines = Vec::new();
    for (origin, text) in doc.files {
        let path = doc.single.clone().unwrap_or_else(|| doc.dir.join(origin));
        lines.extend(text.lines().map(|line| (path.clone(), line.to_owned())));
    }
    Ok(lines)
}

// GNU version sort compares the names first without any trailing
// .extension chains, then in full. Compare runs of digits by magnitude
// without converting arbitrary-length numbers to machine integers.
fn version_cmp(mut a: &[u8], mut b: &[u8]) -> Ordering {
    fn weight(c: Option<&u8>) -> i16 {
        match c {
            Some(b'~') => -1,
            None | Some(b'0'..=b'9') => 0,
            Some(c) if c.is_ascii_alphabetic() => *c as i16,
            Some(c) => 256 + *c as i16,
        }
    }
    fn number(s: &mut &[u8]) -> usize {
        while let Some(rest) = s.strip_prefix(b"0") {
            *s = rest;
        }
        s.iter().take_while(|c| c.is_ascii_digit()).count()
    }
    while !a.is_empty() || !b.is_empty() {
        let ord = weight(a.first()).cmp(&weight(b.first()));
        if ord != Ordering::Equal {
            return ord;
        }
        if weight(a.first()) != 0 {
            a = &a[1..];
            b = &b[1..];
            continue;
        }
        let m = number(&mut a);
        let n = number(&mut b);
        let ord = m.cmp(&n).then_with(|| a[..m].cmp(&b[..n]));
        if ord != Ordering::Equal {
            return ord;
        }
        a = &a[m..];
        b = &b[n..];
    }
    Ordering::Equal
}

pub(crate) fn order(a: &str, b: &str) -> Ordering {
    fn stem(mut name: &str) -> &str {
        while let Some((base, suffix)) = name.rsplit_once('.') {
            if suffix.is_empty()
                || suffix.as_bytes()[0].is_ascii_digit()
                || !suffix
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'~')
            {
                break;
            }
            name = base;
        }
        name
    }
    version_cmp(stem(a).as_bytes(), stem(b).as_bytes())
        .then_with(|| version_cmp(a.as_bytes(), b.as_bytes()))
        .then_with(|| a.cmp(b))
}

pub(crate) fn safe_name(name: &str) -> bool {
    !name.starts_with('.') && !name.contains(['/', ']', '\r', '\n', '\0']) && !name.is_empty()
}

fn filename(path: &Path) -> io::Result<&str> {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|n| safe_name(n))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unsupported policy filename {}", path.display()),
            )
        })
}

pub fn read_sorted_d_files(from: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b".") || !bytes.ends_with(b".rules") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_file() || kind.is_symlink() {
            filename(&entry.path())?;
            if !entry.path().metadata()?.is_file() {
                return Err(io::Error::other(format!(
                    "Not a regular rule file: {}",
                    entry.path().display()
                )));
            }
            files.push(entry.path());
        }
    }
    // Only validated UTF-8 basenames reach the comparator.
    files.sort_by(|a, b| order(filename(a).unwrap(), filename(b).unwrap()));
    Ok(files)
}

fn read(path: &Path, single: bool) -> io::Result<(String, String)> {
    if !path.metadata()?.is_file() || (single && path.is_symlink()) {
        return Err(io::Error::other(format!(
            "Unsafe active rule file: {}",
            path.display()
        )));
    }
    let text = fs::read_to_string(path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("NUL in {}", path.display()),
        ));
    }
    Ok((filename(path)?.to_owned(), text))
}

pub(crate) fn from_disk(path: &Path) -> io::Result<Document> {
    let parent = path.parent().unwrap_or(Path::new(""));
    let legacy = parent.join("fapolicyd.rules");
    let compiled = parent.join("compiled.rules");
    let directory = path.is_dir()
        || (path.file_name().is_some_and(|n| n == "rules.d") && !path.try_exists()?);
    let single = if !directory {
        Some(path.to_owned())
    } else if legacy.try_exists()? || legacy.is_symlink() {
        Some(legacy)
    } else {
        let paths = if path.is_dir() {
            read_sorted_d_files(path)?
        } else {
            vec![]
        };
        if !paths.is_empty() {
            let files = paths
                .iter()
                .map(|p| read(p, false))
                .collect::<io::Result<_>>()?;
            return Ok(Document {
                files,
                dir: path.to_owned(),
                ..Default::default()
            });
        }
        if compiled.try_exists()? || compiled.is_symlink() || !path.is_dir() {
            Some(compiled)
        } else {
            None
        }
    };
    let files = single
        .iter()
        .map(|p| read(p, true))
        .collect::<io::Result<_>>()?;
    Ok(Document {
        files,
        single,
        dir: path.to_owned(),
        ..Default::default()
    })
}

pub(crate) fn from_editor(text: &str) -> Result<Document, Error> {
    if text.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in rules").into());
    }
    let mut doc = Document::default();
    let mut origin = None;
    let mut body = String::new();
    for (num, line) in text.split_inclusive('\n').enumerate() {
        let trimmed = line.trim();
        if !trimmed.starts_with('[') {
            body.push_str(line);
            continue;
        }
        let name = match marker::parse(StrTrace::new(trimmed)) {
            Ok((rest, path)) if rest.current.is_empty() => path,
            _ => return Err(MalformedFileMarker(num + 1, trimmed.to_owned())),
        };
        let name = name.to_str().unwrap();
        if !safe_name(name) {
            return Err(MalformedFileMarker(num + 1, trimmed.to_owned()));
        }
        if origin.is_some() || !body.trim().is_empty() {
            // Exactly one LF separates a body from the following marker.
            // Any additional newlines belong to that body.
            if body.ends_with('\n') {
                body.pop();
            }
            doc.files
                .push((origin.unwrap_or_else(|| "00-analyzer.rules".into()), body));
        }
        if doc.files.iter().any(|(n, _)| n == name) {
            return Err(MalformedFileMarker(num + 1, trimmed.to_owned()));
        }
        body = String::new();
        origin = Some(name.to_owned());
    }
    doc.files
        .push((origin.unwrap_or_else(|| "00-analyzer.rules".into()), body));
    doc.files.sort_by(|a, b| order(&a.0, &b.0));
    Ok(doc)
}

#[cfg(test)]
mod test {
    use crate::error;
    use crate::load::{from_editor, rules_from_disk};
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn to_map(txt: &str) -> Result<HashMap<PathBuf, Vec<String>>, error::Error> {
        let mut mapped: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for (name, body) in from_editor(txt)?.files {
            let p = PathBuf::from(name);
            for r in body.lines() {
                if !mapped.contains_key(&p) {
                    mapped.insert(p.clone(), vec![]);
                }
                mapped.get_mut(&p).unwrap().push(r.to_string());
            }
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
            from_editor("[foo.rules] allow perm=any all : all"),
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
