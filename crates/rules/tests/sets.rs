/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_rules::ops::Changeset;
use fapolicy_rules::read::deserialize_rules_db as parse;
use fapolicy_rules::DEFAULT_TARGET;

#[test]
fn references_follow_compilation_order_and_preserve_source() {
    let text = "[20-use.rules]\nallow perm=open uid=%my_uids gid=%my_uids : dir=%paths\n[10-base.rules]\n%my_uids=0,1000\n%paths=/usr/,/bin/";
    let db = parse(text).unwrap();
    assert_eq!(db.validation_error(), None);
    assert_eq!(db.sets()[0].name, "my_uids");
    assert_eq!(db.rule(1).unwrap().msg, None);
    assert_eq!(db.rule(1).unwrap().text, text.lines().nth(1).unwrap());
    let db = parse(&text.replace("10-base", "30-base")).unwrap();
    assert!(db
        .validation_error()
        .unwrap()
        .starts_with("20-use.rules:1: Set %my_uids"));
    assert!(!db.rule(1).unwrap().valid);
}

#[test]
fn invalid_set_operations_and_uses_are_reported() {
    for (text, expected) in [
        ("%ids=0\n%ids=1", "already defined"),
        ("%languages+=text/x-test", "before"),
        ("%languages=1\n%languages+=text/x-test", "string set"),
        ("%languages=text/plain\n%languages+=", "Empty"),
        ("%languages=text/plain\n%languages+=glob:/tmp/*", "glob:"),
        ("%other=text/plain\n%other+=text/x-test", "Only"),
        ("%ids=1,2\nallow perm=any all : path=%ids", "String"),
        ("%ids=1,abc\nallow perm=any uid=%ids : all", "Unsigned"),
        (
            "%paths=glob:/tmp/*\nallow perm=any all : dir=%paths",
            "glob:",
        ),
        (
            "%paths=glob:/tmp/*\nallow perm=any all : ftype=%paths",
            "glob:",
        ),
        ("%ids=1\nallow perm=any trust=%ids : all", "trust"),
        ("%ids=1\nallow perm=any pattern=%ids : all", "pattern"),
        ("allow perm=any all : ftype=%unknown", "%unknown"),
    ] {
        let db = parse(&format!("[test.rules]\n# comment\n\n{text}")).unwrap();
        let error = db.validation_error().unwrap_or_else(|| panic!("{text}"));
        let line = text.lines().count() + 2;
        assert!(error.starts_with(&format!("test.rules:{line}:")), "{error}");
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn appends_are_ordered_and_revalidated_for_the_target() {
    let text = "[10-base.rules]\n%languages=text/plain\n[11-extra.rules]\n%languages+=text/x-test\n%languages+=text/x-test\nallow perm=any all : ftype=%languages";
    let mut changes = Changeset::default();
    let db = changes.set(text).unwrap();
    assert_eq!(db.validation_error(), None);
    assert_eq!(db.sets().len(), 3);
    assert_eq!(
        db.effective_set("languages").unwrap().values,
        ["text/plain", "text/x-test"]
    );
    changes.set_target((1, 6, 0));
    let db = changes.get();
    assert_eq!(db.errors().count(), 2);
    assert_eq!(
        db.effective_set("languages").unwrap().values,
        ["text/plain"]
    );
    assert_eq!(db.editor_text(), text);
    changes.set_target(DEFAULT_TARGET);
    assert_eq!(changes.get().validation_error(), None);
    assert_eq!(changes.get().editor_text(), text);
}

#[test]
fn references_distinguish_signedness_and_special_paths() {
    for (field, values, valid) in [
        ("uid", "0,1000", true),
        ("gid", "-1,2", false),
        ("pid", "-1,2", true),
        ("pid", "1,2", false),
    ] {
        let db = parse(&format!("%ids={values}\nallow perm=any {field}=%ids : all")).unwrap();
        assert_eq!(db.rule(1).unwrap().valid, valid);
    }
    let db = parse("%ids=1,2\nallow perm=any pid=%ids : all").unwrap();
    assert_eq!(db.validate_for((1, 3, 6)).validation_error(), None);
    let db = parse("%paths=ld_so,glob:/home/*\nallow perm=any all : path=%paths").unwrap();
    assert_eq!(db.rule(1).unwrap().msg, None);
    assert!(db
        .validate_for((1, 6, 0))
        .validation_error()
        .unwrap()
        .contains("glob:"));
    let db = parse("allow perm=any all : path=ld_so")
        .unwrap()
        .validate_for((2, 0, 1));
    assert!(db.rule(1).unwrap().msg.as_ref().unwrap().contains("ld_so"));
    assert_eq!(db.validation_error(), None);
    let db = parse(r#"allow perm=any exe="/bin/foo" : all"#)
        .unwrap()
        .validate_for((1, 6, 0));
    assert!(db.validation_error().unwrap().contains("Quoted"));
}
