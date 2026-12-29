/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::parser::error::RuleParseError::InvalidValue;
use crate::parser::parse::{StrTrace, TraceResult};
use crate::parser::value::value;
use crate::{Set, SetReference};
use nom::bytes::complete::{tag, take_while1};
use nom::combinator::{cut, opt};

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(super) fn reference<'a>(i: StrTrace<'a>, field: &str) -> TraceResult<'a, SetReference> {
    let (rest, value) = value(i, field)?;
    let name = value.strip_prefix('%').unwrap_or_default();
    if name.is_empty() || !name.chars().all(name_char) {
        return Err(nom::Err::Error(InvalidValue(i, "Invalid set reference")));
    }
    Ok((
        rest,
        SetReference {
            field: field.into(),
            name: name.into(),
        },
    ))
}

pub fn parse(i: StrTrace) -> TraceResult<Set> {
    let (rest, _) = tag("%")(i)?;
    let (rest, name) = take_while1::<_, _, super::parse::TraceError>(name_char)(rest)
        .map_err(|_| nom::Err::Failure(InvalidValue(rest, "Expected a set name")))?;
    let (rest, append) = opt(tag("+"))(rest)?;
    let (rest, _) = tag::<_, _, super::parse::TraceError>("=")(rest)
        .map_err(|_| nom::Err::Failure(InvalidValue(rest, "Expected = or += after set name")))?;
    let (rest, values) = cut(|v| value(v, "%"))(rest)?;
    let mut set = Set::new(name.current, values.split(',').map(String::from).collect());
    set.append = append.is_some();
    Ok((rest, set))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_set() {
        let def = "%lang=application/x-bytecode.ocaml,application/x-bytecode.python,application/java-archive,text/x-java";
        let md = parse(def.into()).ok().unwrap().1;

        assert_eq!("lang", md.name);
        assert_eq!(
            vec![
                "application/x-bytecode.ocaml",
                "application/x-bytecode.python",
                "application/java-archive",
                "text/x-java"
            ],
            md.values
        );
    }
}
