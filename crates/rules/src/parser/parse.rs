/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::parser::error::RuleParseError;
use crate::parser::error::RuleParseError::*;
use crate::parser::object;
use crate::parser::subject;
use crate::parser::trace::Trace;
use crate::parser::value::value;
use nom::bytes::complete::tag;
use nom::character::complete::space1;
use nom::combinator::rest;

use crate::dir_type::DirType;
use crate::{Object, Subject};
use nom::IResult;

// general parser defs and functions

pub type StrTrace<'a> = Trace<&'a str>;
pub(crate) type TraceError<'a> = RuleParseError<StrTrace<'a>>;
pub(crate) type NomTraceError<'a> = nom::error::Error<StrTrace<'a>>;
pub(crate) type TraceResult<'a, O> = IResult<StrTrace<'a>, O, TraceError<'a>>;

#[derive(Debug)]
pub(crate) struct SubObj {
    pub subject: Subject,
    pub object: Object,
}

pub(crate) fn dir_type(i: StrTrace) -> TraceResult<DirType> {
    let (rest, values) = value(i, "dir")?;
    let dir = match values.as_str() {
        "execdirs" => DirType::ExecDirs,
        "systemdirs" => DirType::SystemDirs,
        "untrusted" => DirType::Untrusted,
        _ if values.split(',').all(|v| {
            v.starts_with('/') || matches!(v, "execdirs" | "systemdirs" | "untrusted")
        }) =>
        {
            DirType::Path(values)
        }
        _ => return Err(nom::Err::Error(ExpectedDirPath(i))),
    };
    Ok((rest, dir))
}

pub(crate) fn trust_flag(i: StrTrace) -> TraceResult<bool> {
    let (rest, values) = value(i, "trust")?;
    match values.as_str() {
        "1" => Ok((rest, true)),
        "0" => Ok((rest, false)),
        _ => Err(nom::Err::Error(ExpectedBoolean(i, i))),
    }
}

pub(crate) fn subject_object_parts(i: StrTrace) -> TraceResult<SubObj> {
    let (rest, subject) = subject::parse_until_separator(i)?;
    if subject.parts.is_empty() {
        return Err(nom::Err::Error(MissingSubject(i)));
    }
    let (rest, _) = tag(":")(rest)
        .map_err(|_: nom::Err<TraceError>| nom::Err::Error(MissingSeparator(rest)))?;
    let (rest, _) =
        space1(rest).map_err(|_: nom::Err<TraceError>| nom::Err::Error(MissingObject(rest)))?;
    let (rest, object) = object::parse(rest)?;
    if object.parts.is_empty() {
        return Err(nom::Err::Error(MissingObject(rest)));
    }
    Ok((rest, SubObj { subject, object }))
}

pub(crate) fn end_of_rule(i: StrTrace) -> nom::IResult<StrTrace, (), RuleParseError<StrTrace>> {
    match rest(i) {
        Ok((rem, v)) if v.current.is_empty() => Ok((rem, ())),
        Ok((_, v)) => Err(nom::Err::Error(ExpectedEndOfInput(v))),
        res => res.map(|(rem, _)| (rem, ())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dir_type::DirType;
    use assert_matches::assert_matches;

    #[test]
    fn parse_trust_flag() {
        assert!(trust_flag("1".into()).ok().unwrap().1);
        assert!(!trust_flag("0".into()).ok().unwrap().1);
        assert_eq!(None, trust_flag("2".into()).ok());
        assert_eq!(None, trust_flag("foo".into()).ok());
    }

    #[test]
    fn parse_dir_flag() {
        assert_eq!(
            dir_type("systemdirs".into()).unwrap().1,
            DirType::SystemDirs
        );
        assert_eq!(dir_type("execdirs".into()).unwrap().1, DirType::ExecDirs);
        assert_eq!(dir_type("untrusted".into()).unwrap().1, DirType::Untrusted);
        assert_eq!(
            dir_type("/mydir/".into()).unwrap().1,
            DirType::Path("/mydir/".to_string())
        );

        assert_matches!(
            dir_type("reldir/".into()),
            Err(nom::Err::Error(ExpectedDirPath(_)))
        );

        assert_matches!(
            dir_type("./reldir/".into()),
            Err(nom::Err::Error(ExpectedDirPath(_)))
        );
    }
}
