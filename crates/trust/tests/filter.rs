/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_trust::filter::{load, parse, write, Line, DB};
use std::fs;
use tempfile::NamedTempFile;

#[test]
fn physical_lines_survive_read_edit_and_write() {
    let f = NamedTempFile::new().unwrap();
    let path = f.path().to_str().unwrap();
    for ending in ["", "\n", "\n  \n", "\r\n"] {
        let text = format!("\n  # retained  \r\n+\t/  \r\n    \n -\tusr/share/\n  + *.py{ending}");
        fs::write(path, &text).unwrap();
        let db = load::file(path).unwrap();
        assert!(db.is_valid());
        assert_eq!(db.text(), text);
        let edit = db.text().replace("*.py", "手稿..lua");
        write::db(&load::mem(&edit).unwrap(), f.path()).unwrap();
        assert_eq!(fs::read(path).unwrap(), edit.as_bytes());
    }
}

#[test]
fn invalid_lines_stay_readable_and_block_the_writer() {
    let f = NamedTempFile::new().unwrap();
    fs::write(f.path(), "+ /\n").unwrap();
    for (text, number) in [
        (" + /usr/", 1),
        ("+ /\n # comment\n\n  - usr/\n", 4),
        ("+ /\n + usr/\n  - share/\n + opt/\n   + cache/", 5),
        ("+ /\nusr/share/", 2),
        ("+ /\n\t- usr/", 2),
        ("+ /\n -\n", 2),
        ("+ /\n -", 2),
        ("+ /\n -  \t", 2),
        ("+ /\n -usr/", 2),
        ("+ /\n# comment\0suffix", 2),
        ("+ /a/../b", 1),
        ("+ /\n - ../tmp/", 2),
        ("+ /a//..", 1),
    ] {
        let db = load::mem(text).unwrap();
        assert!(!db.is_valid(), "{text:?}");
        assert_eq!(db.text(), text);
        assert_eq!(
            db.iter().nth(number - 1).unwrap().to_string(),
            text.lines().nth(number - 1).unwrap()
        );
        let message = load::with_error_message(text).unwrap_err();
        assert!(message.starts_with(&format!("Line {number}:")), "{message}");
        assert!(parse::decider(&text.lines().collect::<Vec<_>>()).is_err());
        assert!(write::db(&db, f.path()).is_err());
    }
    for db in [
        DB::from(vec![Line::Valid("+ /bad/../path".into())]),
        load::mem(" # no rules\n").unwrap(),
    ] {
        assert!(write::db(&db, f.path()).is_err());
    }
    assert_eq!(fs::read_to_string(f.path()).unwrap(), "+ /\n");
}

#[test]
fn depth_counts_levels_and_ignores_siblings() {
    let mut text = "+ /\n".to_owned();
    for indent in 1..=62 {
        text.push_str(&format!("{}- component/\n", " ".repeat(indent)));
    }
    assert!(load::with_error_message(&text).is_ok());
    text.push_str(&format!("{}+ leaf\n", " ".repeat(63)));
    let message = load::with_error_message(&text).unwrap_err();
    assert!(message.starts_with("Line 64:") && message.contains("level 64"));
    assert!(load::with_error_message(&"+ /usr/\n".repeat(100)).is_ok());
}

#[test]
fn non_directory_parents_and_relative_roots_are_advisory() {
    let text = "\n# parent\n- /foo*\n # comment\n + bar\n + baz\n+ relative\n";
    let db = load::with_error_message(text).unwrap();
    let notes = db.diagnostics();
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|d| d.warning));
    assert!(notes[0].message.starts_with("Line 3:"));
    assert!(notes[0].message.contains("directory"));
    assert!(notes[1].message.starts_with("Line 7:"));
    let f = NamedTempFile::new().unwrap();
    write::db(&db, f.path()).unwrap();
    assert_eq!(fs::read_to_string(f.path()).unwrap(), text);
}
