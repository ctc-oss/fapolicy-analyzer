/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use fapolicy_rules::parser::{rule::parse_with_error_message as parse, set};
use fapolicy_rules::read::deserialize_rules_db;

#[test]
fn quoted_values_and_lists_round_trip() {
    for text in [
        r#"allow perm=execute exe="/a b/c:d" : path="/x y",/z"#,
        r#"allow perm=open exe="/a : b" : dir="/foo bar/""#,
        r#"allow perm=open exe="glob:/a b/*" : path=/x%20y,glob:/tmp/*"#,
        r#"allow perm=open exe="/x \"foo\"\\bar" : path=/foo\bar"#,
    ] {
        let rule = parse(text.into()).unwrap();
        assert_eq!(rule.to_string(), text);
        assert_eq!(parse(rule.to_string().as_str().into()).unwrap(), rule);
    }
    let text = r#"allow perm=open exe="/a\* b" : path=/x%20y"#;
    let rule = parse(text.into()).unwrap();
    assert_eq!(rule.subj.exe().as_deref(), Some(r"/a\* b"));
    assert_eq!(rule.obj.path().as_deref(), Some("/x%20y"));
    let (_, set) = set::parse(r#"%dirs="/a b","/c,/d""#.into()).unwrap();
    assert_eq!(set.values, ["/a b", "/c", "/d"]);
    assert_eq!(set.to_string(), r#"%dirs="/a b",/c,/d"#);
}

#[test]
fn invalid_quote_list_and_glob_forms() {
    for text in [
        r#"allow perm=open exe="/x : all"#,
        r#"allow perm=open all : path="/x"tail"#,
        "allow perm=open all : path=/x,,/y",
        "allow perm=open all : path=/x,glob:relative",
        "allow perm=open exe=glob: : all",
        "allow perm=open all : dir=glob:/x/*",
        "allow perm=open all : ftype=glob:/x/*",
        "allow perm=open comm=glob:/x/* : all",
    ] {
        assert!(parse(text.into()).is_err(), "{text}");
    }
}

#[test]
fn lint_checks_only_literal_paths() {
    for text in [
        "allow perm=execute exe=untrusted : path=ld_so trust=1",
        r#"allow perm=execute exe=glob:/home/*/bin/tool : path="glob:/tmp/a b/*""#,
        "allow perm=execute exe=untrusted,glob:/x/* : path=glob:/y/*,ld_so",
    ] {
        let db = deserialize_rules_db(&format!("[test.rules]\n{text}")).unwrap();
        assert!(db.rule(1).unwrap().valid, "{text}");
        assert_eq!(db.rule(1).unwrap().msg, None, "{text}");
    }
    let db = deserialize_rules_db(
        "[test.rules]\nallow perm=execute all : path=ld_so,/no-such-fapolicy-file[1] trust=1",
    )
    .unwrap();
    let message = db.rule(1).unwrap().msg.as_deref().unwrap();
    assert!(message.ends_with("/no-such-fapolicy-file[1]"), "{message}");
}
