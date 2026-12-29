/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use nom::branch::alt;
use nom::bytes::complete::tag;

use nom::character::complete::{alphanumeric1, multispace0};

use nom::sequence::{delimited, terminated};

use crate::object::Part as ObjPart;

use crate::parser::error::RuleParseError::*;

use crate::Object;

use crate::parser::parse::{trust_flag, StrTrace, TraceError, TraceResult};
use crate::parser::value::value;

fn obj_part(i: StrTrace) -> TraceResult<ObjPart> {
    let (ii, x) = alt((tag("all"), terminated(alphanumeric1, tag("="))))(i)
        .map_err(|_: nom::Err<TraceError>| nom::Err::Error(ObjectPartExpected(i)))?;

    if ii.current.starts_with('%') || ii.current.starts_with("\"%") {
        match x.current {
            "dir" | "path" | "device" | "ftype" | "sha256hash" | "filehash" | "mode" => {
                return super::set::reference(ii, x.current).map(|(r, v)| (r, ObjPart::SetRef(v)))
            }
            "trust" => {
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
            Ok((ii, ObjPart::All))
        }
        "filehash" | "sha256hash" => {
            let (rest, values) = value(ii, x.current)?;
            Ok((
                rest,
                ObjPart::FileHash {
                    legacy: x.current == "sha256hash",
                    values: values.split(',').map(String::from).collect(),
                },
            ))
        }
        "mode" => value(ii, "mode").map(|(r, v)| (r, ObjPart::Mode(v))),
        "dir" => crate::parser::parse::dir_type(ii).map(|(r, v)| (r, ObjPart::Dir(v))),
        "ftype" => {
            value(ii, "ftype").map(|(r, v)| (r, ObjPart::FileType(crate::Rvalue::Literal(v))))
        }
        "device" => value(ii, "device").map(|(r, v)| (r, ObjPart::Device(v))),
        "path" => value(ii, "path").map(|(r, v)| (r, ObjPart::Path(v))),
        "trust" => trust_flag(ii).map(|(r, v)| (r, ObjPart::Trust(v))),
        _ => Err(nom::Err::Error(UnknownObjectPart(i))),
    }
}

pub(crate) fn parse(i: StrTrace) -> TraceResult<Object> {
    let mut ii = i;
    let mut parts = vec![];
    loop {
        if ii.current.trim().is_empty() {
            break;
        }

        if parts.len() == 11 {
            return Err(nom::Err::Error(InvalidValue(
                ii,
                "At most 11 object fields are allowed",
            )));
        }

        let (i, part) = delimited(multispace0, obj_part, multispace0)(ii)?;
        ii = i;
        parts.push(part);
    }

    Ok((ii, Object::new(parts)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dir_type::DirType;
    use assert_matches::assert_matches;

    #[test]
    fn parse_obj_part() {
        assert_eq!(ObjPart::All, obj_part("all".into()).ok().unwrap().1);
    }

    #[test]
    fn parse_obj() {
        assert_eq!(
            Object::new(vec![ObjPart::All, ObjPart::Trust(true)]),
            parse("all trust=1".into()).ok().unwrap().1
        );

        assert_eq!(
            Object::new(vec![ObjPart::Trust(true)]),
            parse("trust=1".into()).ok().unwrap().1
        );

        // ordering matters
        assert_eq!(
            Object::new(vec![ObjPart::Trust(true), ObjPart::All]),
            parse("trust=1 all".into()).ok().unwrap().1
        );
    }

    #[test]
    fn unknown_part() {
        assert_matches!(
            obj_part("dir=/tmp".into()).ok().map(|f| f.1),
            Some(ObjPart::Dir(_))
        );
        assert_matches!(
            obj_part("foo=/tmp".into()).err(),
            Some(nom::Err::Error(UnknownObjectPart(_)))
        );
    }

    #[test]
    fn dir_types() {
        assert_matches!(
            obj_part("dir=/tmp".into()).ok().map(|f| f.1),
            Some(ObjPart::Dir(DirType::Path(_)))
        );
        assert_matches!(
            obj_part("dir=tmp".into()).err(),
            Some(nom::Err::Error(ExpectedDirPath(_)))
        );
    }
}
