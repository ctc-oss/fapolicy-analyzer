/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_rules::parser::rule::parse_with_error_message;
use fapolicy_rules::read::deserialize_rules_db as parse;
use fapolicy_rules::{Permission, SubjPart, DEFAULT_TARGET};

#[test]
fn credentials_and_implicit_open() {
    let rule = parse_with_error_message("allow uid=0 : all".into()).unwrap();
    assert_eq!(rule.perm, Permission::Open);
    assert_eq!(rule.subj.parts, [SubjPart::Uid(0)]);
    for text in [
        "allow perm=open ppid=2 comm=nfsd : all",
        "allow perm=execute uid=mock : all",
        "allow uid=0,alice gid=wheel,1000 auid=mock : all",
        "allow perm=any uid=4294967295 auid=4294967295 sessionid=4294967295 : all",
        "allow perm=any pid=-1 ppid=-2147483648,2147483647 : all",
        "allow perm=open dir=/usr/ ftype=application/x-executable : all",
        "%ids=0,4294967295\nallow auid=%ids sessionid=%ids : all",
        "%pids=-1,2\nallow ppid=%pids : all",
        "%dirs=/bin/,/usr/bin/\nallow dir=%dirs : all",
        "%types=text/plain\nallow ftype=%types : all",
    ] {
        let db = parse(text).unwrap();
        assert_eq!(db.validation_error(), None, "{text}");
        assert_eq!(db.rule(1).unwrap().text, text.lines().last().unwrap());
    }
}

#[test]
fn invalid_subjects_and_malformed_rules() {
    for text in [
        "allow perm=open uid=-1 : all",
        "allow perm=open gid=42,-1 : all",
        "allow perm=open auid=-1 : all",
        "allow perm=open sessionid=-1 : all",
        "allow perm=open sessionid=root : all",
        "allow perm=open uid=4294967296 : all",
        "allow perm=open pid=2147483648 : all",
        "allow perm=open ppid=-2147483649 : all",
        "allow perm=open ppid=two : all",
        "allow perm=open uid=12x : all",
        "allow perm=open uid=0 trust=2 : all",
        "allow perm=open uid=0 trust=1uid=2 : all",
        "allow perm=open uid=0 pattern=bogus : all",
        "allow perm=open pattern=normal,static : all",
        "allow perm=open trust=0,1 : all",
        "allow perm=open all : trust=2",
        "allow perm=open : all",
        "allow perm=open all :",
        "allow perm=open all",
        "allow perm=openxyz all : all",
        "allow all : all",
        "allow perm=open all : sha256has=abc",
        "allow perm=open all : uid=0",
        "allow perm=open path=/bin/sh : all",
        "%ids=0,4294967296\nallow uid=%ids : all",
    ] {
        let db = parse(text).unwrap();
        assert!(db.validation_error().is_some(), "{text}");
        assert!(!db.rule(1).unwrap().valid, "{text}");
    }
    for pattern in ["normal", "static", "ld_so", "ld_preload"] {
        let text = format!("allow perm=open pattern={pattern} : all");
        assert_eq!(parse(&text).unwrap().validation_error(), None);
    }
}

#[test]
fn counts_both_sides_independently_including_repeated_fields() {
    for (target, max) in [((1, 4, 2), 8), ((1, 4, 3), 11), (DEFAULT_TARGET, 11)] {
        for (subjects, objects, valid) in
            [(max, max, true), (max + 1, 1, false), (1, max + 1, false)]
        {
            let s = vec!["uid=0"; subjects].join(" ");
            let o = vec!["trust=1"; objects].join(" ");
            let text = format!("allow perm=open {s} : {o}");
            let db = parse(&text).unwrap().validate_for(target);
            assert_eq!(db.rule(1).unwrap().valid, valid, "{target:?} {text}");
            if !valid {
                let message = db.validation_error().unwrap();
                let side = if subjects > max { "subject" } else { "object" };
                assert!(message.contains(&format!("{max} {side}")), "{message}");
            }
        }
    }
}

#[test]
fn historical_fields_and_directory_keywords() {
    for (text, old, new) in [
        ("allow device=/dev/test : all", (1, 3, 5), (1, 3, 6)),
        ("allow uid=-1 : all", (1, 3, 6), (1, 3, 7)),
        ("allow perm=any all : mode=0755", (1, 4, 5), (1, 5, 0)),
    ] {
        let db = parse(text).unwrap().validate_for(old);
        assert_eq!(db.validation_error(), None, "{text}");
        let db = db.validate_for(new);
        assert!(db.validation_error().is_some(), "{text}");
        assert_eq!(db.rule(1).unwrap().text, text);
    }
    let db = parse("allow perm=open all : device=/dev/test").unwrap();
    assert_eq!(db.validation_error(), None);
    for text in [
        "allow dir=untrusted : all",
        "%dirs=untrusted,/usr/\nallow perm=any all : dir=%dirs",
    ] {
        let db = parse(text).unwrap();
        assert!(db
            .rule(1)
            .unwrap()
            .msg
            .as_ref()
            .unwrap()
            .contains("deprecated"));
        assert_eq!(db.validate_for((1, 5, 0)).rule(1).unwrap().msg, None);
    }
}

#[test]
fn hash_names_lists_and_digest_advice_follow_target() {
    let short = "a".repeat(64);
    let long = "b".repeat(128);
    for text in [
        format!("allow perm=open all : filehash={short},{long}"),
        format!("%digests={short},{long}\nallow perm=open all : filehash=%digests"),
    ] {
        let db = parse(&text).unwrap();
        assert_eq!(db.validation_error(), None);
        assert_eq!(db.rule(1).unwrap().msg, None);
        assert!(db.validate_for((1, 4, 1)).validation_error().is_some());
    }
    let text = format!("allow perm=open all : sha256hash={short}");
    let rule = parse_with_error_message(text.as_str().into()).unwrap();
    assert_eq!(rule.to_string(), text);
    let db = parse(&text).unwrap();
    assert!(db
        .rule(1)
        .unwrap()
        .msg
        .as_ref()
        .unwrap()
        .contains("deprecated"));
    assert_eq!(db.validate_for((1, 4, 1)).rule(1).unwrap().msg, None);
    for item in [
        "abcd".to_owned(),
        format!("0x{short}"),
        "A".repeat(64),
        "a".repeat(96),
    ] {
        let db = parse(&format!("allow perm=open all : filehash={item}")).unwrap();
        assert_eq!(db.validation_error(), None);
        assert!(db.rule(1).unwrap().msg.as_ref().unwrap().contains("digest"));
    }
    let db = parse(&format!("allow perm=open all : sha256hash={long}"))
        .unwrap()
        .validate_for((1, 4, 1));
    assert_eq!(db.validation_error(), None);
    assert!(db.rule(1).unwrap().msg.as_ref().unwrap().contains("digest"));
}

#[test]
fn constrained_all_is_not_a_short_circuit() {
    let db = parse("allow perm=any all trust=0 : all\ndeny perm=any all : all").unwrap();
    assert_eq!(db.rule(1).unwrap().msg, None);
}

#[test]
fn invalid_value_span_uses_source_byte_offsets() {
    use fapolicy_rules::parser::errat::ErrorAt;
    use fapolicy_rules::parser::rule;
    let text = r#"allow perm=open all : path="/tmp/é x"junk"#;
    let Err(nom::Err::Error(error)) = rule::parse(text.into()) else {
        panic!("expected a diagnostic");
    };
    let ErrorAt(_, start, end) = ErrorAt::from(error);
    assert_eq!(&text[start..end], "junk");
}
