/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use std::path::Path;

use nom::branch::alt;
use nom::character::complete::multispace0;
use nom::combinator::{eof, map, recognize};
use nom::sequence::tuple;

use crate::db::{Entry, DB};
use crate::document::Document;
use crate::error::Error;
use crate::linter::lint::lint_db;
use crate::load;
use crate::parser::parse::{StrTrace, TraceResult};
use crate::parser::{comment, rule, set};

fn parse_line(i: &str) -> Option<Entry> {
    let result = alt((
        map(blank_line, |_| None),
        map(comment::parse, |v| Some(Entry::Comment(v))),
        map(set::parse, |v| Some(Entry::ValidSet(v))),
        map(rule::parse, |v| Some(Entry::ValidRule(v))),
    ))(StrTrace::new(i));

    let error = match result {
        Ok((rest, entry)) if rest.current.is_empty() => return entry,
        Ok((rest, _)) => format!("Unexpected trailing input: {}", rest.current),
        Err(nom::Err::Error(e)) | Err(nom::Err::Failure(e)) => e.to_string(),
        Err(e) => format!("{e:?}"),
    };
    let text = i.to_string();
    Some(if i.starts_with('%') {
        Entry::InvalidSet { text, error }
    } else {
        Entry::Invalid { text, error }
    })
}

fn blank_line(i: StrTrace) -> TraceResult<StrTrace> {
    recognize(tuple((multispace0, eof)))(i)
}

pub fn deserialize_rules_db(text: &str) -> Result<DB, Error> {
    Ok(read_rules_db(load::from_editor(text)?))
}

pub fn load_rules_db(path: &str) -> Result<DB, Error> {
    Ok(read_rules_db(load::from_disk(Path::new(path))?))
}

fn read_rules_db(mut document: Document) -> DB {
    let mut lookup = Vec::new();
    for (origin, text) in &document.files {
        for (index, line) in text.lines().enumerate() {
            if let Some(entry) = parse_line(line.trim()) {
                document.lines.push(index + 1);
                lookup.push((origin.clone(), entry));
            }
        }
    }
    let mut db = lint_db(DB::from_sources(lookup));
    db.attach(document);
    db.validate_for(crate::DEFAULT_TARGET)
}

#[cfg(test)]
mod tests {
    use crate::read::deserialize_rules_db;

    #[test]
    fn partial_sets_and_malformed_rules_are_retained() {
        let db = deserialize_rules_db(
            "[custom.rules]\n%users=alice,\nallow perm=any all : all invalid\ndeny perm=any all : all",
        )
        .unwrap();
        let set = db.sets()[0];
        assert!(!set.valid);
        assert_eq!(set.text, "%users=alice,");
        assert_eq!(set.origin, "custom.rules");
        let rule = db.rule(1).unwrap();
        assert!(!rule.valid);
        assert_eq!(rule.text, "allow perm=any all : all invalid");
        assert!(db.rule(2).unwrap().valid);
    }
}
