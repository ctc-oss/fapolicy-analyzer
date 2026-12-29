/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::{Entry, DB};
use crate::dir_type::DirType;
use crate::Rule;
use is_executable::IsExecutable;
use std::path::PathBuf;

pub(crate) const L001_MESSAGE: &str = "Using any+all+all here will short-circuit all other rules";
pub(crate) const L002_MESSAGE: &str = "The subject exe not exist at";
pub(crate) const L003_MESSAGE_A: &str = "object does not exist at";
pub(crate) const L003_MESSAGE_B: &str = "The object should be a";
pub(crate) const L004_MESSAGE: &str = "Duplicate of rule";
pub(crate) const L005_MESSAGE: &str = "Directory should have trailing slash";
pub(crate) const L006_MESSAGE: &str = "The subject exe is a directory";
pub(crate) const L007_MESSAGE: &str = "The subject exe is not executable";

pub fn l001(fk: usize, r: &Rule, db: &DB) -> Option<String> {
    let id = db.rule_rev(fk).map(|e| e.id).unwrap();
    if id < db.rules().len() // rules are indexed from 1
        && r.perm.is_any()
        && r.subj.parts.len() == 1
        && r.subj.is_all()
        && r.obj.parts.len() == 1
        && r.obj.is_all()
    {
        Some(L001_MESSAGE.to_string())
    } else {
        None
    }
}

fn literal_paths<'a>(field: &str, values: &'a str) -> impl Iterator<Item = &'a str> {
    let keywords: &[&str] = match field {
        "exe" => &["untrusted"],
        "path" => &["ld_so"],
        "dir" => &["execdirs", "systemdirs", "untrusted"],
        _ => &[],
    };
    values.split(',').filter(move |path| {
        !path.starts_with("glob:") && !path.starts_with('%') && !keywords.contains(path)
    })
}

fn executables(r: &Rule) -> impl Iterator<Item = &str> {
    r.subj
        .parts
        .iter()
        .filter_map(|part| match part {
            crate::SubjPart::Exe(values) => Some(literal_paths("exe", values)),
            _ => None,
        })
        .flatten()
}

pub fn l002_subject_path_missing(_: usize, r: &Rule, _db: &DB) -> Option<String> {
    executables(r)
        .find(|p| is_missing(p))
        .map(|p| format!("{L002_MESSAGE} {p}"))
}

fn is_missing(p: &str) -> bool {
    !PathBuf::from(p).exists()
}

fn is_dir(p: &str) -> bool {
    PathBuf::from(p).is_dir()
}

fn is_file(p: &str) -> bool {
    PathBuf::from(p).is_file()
}

fn is_executable(p: &str) -> bool {
    PathBuf::from(p).is_executable()
}

fn path_does_not_exist_message(t: &str, p: &str) -> String {
    format!("{L003_MESSAGE_A} {t} {p}")
}

fn exe_is_a_directory(p: &str) -> String {
    format!("{L006_MESSAGE} at {p}")
}

fn exe_is_not_executable(p: &str) -> String {
    format!("{L007_MESSAGE} at {p}")
}

fn wrong_type_message(t: &str) -> String {
    format!("{L003_MESSAGE_B} {t}")
}

pub fn l003_object_path_missing(_: usize, r: &Rule, _db: &DB) -> Option<String> {
    use crate::object::Part;

    r.obj.parts.iter().find_map(|part| {
        let (field, values, kind) = match part {
            Part::Device(p) => ("device", p, "device"),
            Part::Path(p) => ("path", p, "file"),
            Part::Dir(DirType::Path(p)) => ("dir", p, "dir"),
            _ => return None,
        };
        literal_paths(field, values).find_map(|path| {
            if is_missing(path) {
                Some(path_does_not_exist_message(kind, path))
            } else if field == "dir" && !is_dir(path) {
                Some(wrong_type_message("dir"))
            } else if field != "dir" && !is_file(path) {
                Some(wrong_type_message("file"))
            } else {
                None
            }
        })
    })
}

pub fn l004_duplicate_rule(fk: usize, r: &Rule, db: &DB) -> Option<String> {
    db.iter()
        .filter_map(|(&fk2, (_, e))| match e {
            Entry::ValidRule(other) if fk != fk2 && other == r => {
                let dupe = db.rule_rev(fk2).map(|e| e.id).unwrap();
                Some(format!("{L004_MESSAGE} {dupe}"))
            }
            _ => None,
        })
        .collect::<Vec<String>>()
        .first()
        .cloned()
}

pub fn l005_object_dir_missing_trailing_slash(_: usize, r: &Rule, _db: &DB) -> Option<String> {
    use crate::object::Part;

    r.obj.parts.iter().find_map(|part| match part {
        Part::Dir(DirType::Path(values))
            if literal_paths("dir", values).any(|p| !p.ends_with('/')) =>
        {
            Some(L005_MESSAGE.to_string())
        }
        _ => None,
    })
}

pub fn l006_l007_subject_exe(_: usize, r: &Rule, _db: &DB) -> Option<String> {
    executables(r).find_map(|p| {
        if is_dir(p) {
            Some(exe_is_a_directory(p))
        } else if !is_executable(p) {
            Some(exe_is_not_executable(p))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use crate::linter::findings::{
        exe_is_a_directory, exe_is_not_executable, path_does_not_exist_message, L004_MESSAGE,
    };
    use crate::read::deserialize_rules_db;
    use std::error::Error;
    use tempfile::NamedTempFile;

    #[test]
    fn lint_duplicates() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db(
            r#"
        [foo.bar]
        # 1
        deny perm=execute all : all
        # 2
        allow perm=open all : all
        %foo=bar
        # 3
        sdfsdf
        # 4
        allow_log perm=open all : all
        # 5
        allow perm=open all : all
        "#,
        )?;
        let r = db.rule(2).unwrap();

        assert!(r.msg.is_some());
        assert!(r.msg.as_ref().unwrap().starts_with(L004_MESSAGE));
        assert!(r.msg.as_ref().unwrap().ends_with(&5.to_string()));
        Ok(())
    }

    #[test]
    fn lint_duplicate_subject_ordering() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db(
            r#"
        [foo.bar]
        deny perm=any gid=1 uid=1 : all
        deny perm=any uid=1 gid=1 : all
        "#,
        )?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        assert!(r.msg.as_ref().unwrap().starts_with(L004_MESSAGE));
        assert!(r.msg.as_ref().unwrap().ends_with(&2.to_string()));
        Ok(())
    }

    #[test]
    fn lint_duplicate_object_ordering() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db(
            r#"
        [foo.bar]
        deny perm=any all : dir=/tmp/ trust=1
        deny perm=any all : trust=1 dir=/tmp/
        "#,
        )?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        assert!(r.msg.as_ref().unwrap().starts_with(L004_MESSAGE));
        assert!(r.msg.as_ref().unwrap().ends_with(&2.to_string()));
        Ok(())
    }

    #[test]
    fn lint_missing_dir() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db("allow perm=any all : dir=/foo")?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        println!("{}", r.msg.as_ref().unwrap());
        assert_eq!(
            r.msg.as_ref().unwrap(),
            &path_does_not_exist_message("dir", "/foo")
        );
        Ok(())
    }

    #[test]
    fn lint_missing_path() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db("allow perm=any all : path=/foo")?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        println!("{}", r.msg.as_ref().unwrap());
        assert_eq!(
            r.msg.as_ref().unwrap(),
            &path_does_not_exist_message("file", "/foo")
        );
        Ok(())
    }

    #[test]
    fn lint_missing_device() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db("allow perm=any all : device=/foo")?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        println!("{}", r.msg.as_ref().unwrap());
        assert_eq!(
            r.msg.as_ref().unwrap(),
            &path_does_not_exist_message("device", "/foo")
        );
        Ok(())
    }

    #[test]
    fn lint_exe_is_a_dir() -> Result<(), Box<dyn Error>> {
        let db = deserialize_rules_db("allow perm=any exe=/ : all")?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        println!("{}", r.msg.as_ref().unwrap());
        assert_eq!(r.msg.as_ref().unwrap(), &exe_is_a_directory("/"));
        Ok(())
    }

    #[test]
    fn lint_exe_is_not_executable() -> Result<(), Box<dyn Error>> {
        let file = NamedTempFile::new()?;
        let file_path_str = file.path().display().to_string();
        let rule_txt = format!("allow perm=any exe={file_path_str} : all");
        println!("{rule_txt}");
        let db = deserialize_rules_db(&rule_txt)?;
        let r = db.rule(1).unwrap();

        assert!(r.msg.is_some());
        println!("{}", r.msg.as_ref().unwrap());
        assert_eq!(
            r.msg.as_ref().unwrap(),
            &exe_is_not_executable(&file_path_str)
        );
        Ok(())
    }
}
