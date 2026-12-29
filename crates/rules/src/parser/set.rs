/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::parser::parse::{StrTrace, TraceResult};
use crate::parser::value::value;
use crate::set::Set;
use nom::bytes::complete::tag;
use nom::character::complete::alphanumeric1;

pub fn parse(i: StrTrace) -> TraceResult<Set> {
    let (rest, _) = tag("%")(i)?;
    let (rest, name) = alphanumeric1(rest)?;
    let (rest, _) = tag("=")(rest)?;
    let (rest, values) = value(rest, "%")?;
    Ok((
        rest,
        Set::new(name.current, values.split(',').map(String::from).collect()),
    ))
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
