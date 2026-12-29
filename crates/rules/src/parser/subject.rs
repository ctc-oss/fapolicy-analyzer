/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use nom::branch::alt;
use nom::bytes::complete::tag;

use nom::character::complete::{alpha1, multispace0};

use nom::sequence::{delimited, terminated};

use crate::parser::error::RuleParseError::*;

use crate::subject::Part as SubjPart;
use crate::Subject;

use crate::parser::parse::{trust_flag, StrTrace, TraceError, TraceResult};
use crate::parser::value::value;

fn subj_part(i: StrTrace) -> TraceResult<SubjPart> {
    let (ii, x) = alt((tag("all"), terminated(alpha1, tag("="))))(i)
        .map_err(|_: nom::Err<TraceError>| nom::Err::Error(SubjectPartExpected(i)))?;

    if ii.current.starts_with('%') || ii.current.starts_with("\"%") {
        match x.current {
            "uid" | "gid" | "pid" | "exe" | "comm" => {
                return super::set::reference(ii, x.current).map(|(r, v)| (r, SubjPart::SetRef(v)))
            }
            "trust" | "pattern" => {
                return Err(nom::Err::Error(InvalidValue(
                    ii,
                    "Sets are not supported on trust or pattern",
                )))
            }
            _ => {}
        }
    }

    match x.current {
        "all" if ii.current.is_empty() || ii.current.starts_with(char::is_whitespace) => {
            Ok((ii, SubjPart::All))
        }
        "uid" | "gid" | "pid" => {
            let (rest, values) = value(ii, x.current)?;
            let id = values
                .parse()
                .map_err(|_| nom::Err::Error(ExpectedInt(ii)))?;
            Ok((
                rest,
                match x.current {
                    "uid" => SubjPart::Uid(id),
                    "gid" => SubjPart::Gid(id),
                    _ => SubjPart::Pid(id),
                },
            ))
        }
        "exe" => value(ii, "exe").map(|(r, v)| (r, SubjPart::Exe(v))),
        "comm" => value(ii, "comm").map(|(r, v)| (r, SubjPart::Comm(v))),
        "pattern" => value(ii, "pattern").map(|(r, v)| (r, SubjPart::Pattern(v))),
        "trust" => trust_flag(ii).map(|(r, v)| (r, SubjPart::Trust(v))),
        _ => Err(nom::Err::Error(UnknownSubjectPart(i))),
    }
}

pub(crate) fn parse(i: StrTrace) -> TraceResult<Subject> {
    let (rest, subject) = parse_until_separator(i)?;
    if !rest.current.trim().is_empty() {
        return Err(nom::Err::Error(SubjectPartExpected(rest)));
    }
    Ok((rest, subject))
}

// Only the start of a fresh token can be the subject/object separator.
pub(crate) fn parse_until_separator(i: StrTrace) -> TraceResult<Subject> {
    let mut ii = i;
    let mut parts = vec![];
    loop {
        if ii.current.trim().is_empty() || ii.current.starts_with(':') {
            break;
        }

        let (i, part) = delimited(multispace0, subj_part, multispace0)(ii)?;
        ii = i;
        parts.push(part);
    }

    // todo;; check for 'all' here, if there are additional entries other than 'trust', its an error

    Ok((ii, Subject::new(parts)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use assert_matches::assert_matches;

    #[test]
    fn parse_subj_part() {
        assert_eq!(SubjPart::All, subj_part("all".into()).ok().unwrap().1);
        assert_eq!(
            SubjPart::Uid(10001),
            subj_part("uid=10001".into()).ok().unwrap().1
        );
        assert_eq!(SubjPart::Gid(0), subj_part("gid=0".into()).ok().unwrap().1);
    }

    #[test]
    fn unknown_part() {
        assert_matches!(
            subj_part("uid=1".into()).ok().map(|f| f.1),
            Some(SubjPart::Uid(_))
        );
        assert_matches!(
            subj_part("foo=bar".into()).err(),
            Some(nom::Err::Error(UnknownSubjectPart(_)))
        );
    }
}
