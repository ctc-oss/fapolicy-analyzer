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
            "uid" | "gid" | "auid" | "sessionid" | "pid" | "ppid" | "exe" | "comm" | "dir"
            | "ftype" | "device" => {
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
        "uid" | "gid" | "auid" | "sessionid" | "pid" | "ppid" => {
            let (rest, values) = value(ii, x.current)?;
            let ids = identifiers(x.current, &values)
                .map_err(|msg| nom::Err::Error(InvalidValue(ii, msg)))?;
            Ok((rest, ids))
        }
        "dir" => crate::parser::parse::dir_type(ii).map(|(r, v)| (r, SubjPart::Dir(v))),
        "ftype" => {
            value(ii, "ftype").map(|(r, v)| (r, SubjPart::FileType(crate::Rvalue::Literal(v))))
        }
        "device" => value(ii, "device").map(|(r, v)| (r, SubjPart::Device(v))),
        "exe" => value(ii, "exe").map(|(r, v)| (r, SubjPart::Exe(v))),
        "comm" => value(ii, "comm").map(|(r, v)| (r, SubjPart::Comm(v))),
        "pattern" => {
            let (rest, pattern) = value(ii, "pattern")?;
            match pattern.as_str() {
                "normal" | "ld_so" | "ld_preload" | "static" => {
                    Ok((rest, SubjPart::Pattern(pattern)))
                }
                _ => Err(nom::Err::Error(ExpectedPattern(ii))),
            }
        }
        "trust" => trust_flag(ii).map(|(r, v)| (r, SubjPart::Trust(v))),
        _ => Err(nom::Err::Error(UnknownSubjectPart(i))),
    }
}

fn identifiers(field: &str, values: &str) -> Result<SubjPart, &'static str> {
    let scalar = match field {
        "uid" => values.parse().map(SubjPart::Uid),
        "gid" => values.parse().map(SubjPart::Gid),
        "auid" => values.parse().map(SubjPart::Auid),
        "sessionid" => values.parse().map(SubjPart::SessionId),
        "pid" => values.parse().map(SubjPart::Pid),
        "ppid" => values.parse().map(SubjPart::Ppid),
        _ => unreachable!(),
    };
    if let Ok(id) = scalar {
        return Ok(id);
    }
    let mut ids = Vec::new();
    for item in values.split(',') {
        let name = matches!(field, "uid" | "gid" | "auid")
            && !item.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '%'))
            && !item.contains(['=', ':']);
        if !name {
            // Retain historical negative values for the target-aware pass.
            if matches!(field, "pid" | "ppid") || item.starts_with('-') {
                item.parse::<i32>()
                    .map_err(|_| "Expected a signed 32-bit ID")?;
            } else {
                item.parse::<u32>()
                    .map_err(|_| "Expected an unsigned 32-bit ID")?;
            }
        }
        ids.push(item.to_owned());
    }
    Ok(SubjPart::Identifiers {
        field: field.into(),
        values: ids,
    })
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

        if parts.len() == 11 {
            return Err(nom::Err::Error(InvalidValue(
                ii,
                "At most 11 subject fields are allowed",
            )));
        }

        let (i, part) = delimited(multispace0, subj_part, multispace0)(ii)?;
        ii = i;
        parts.push(part);
    }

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
