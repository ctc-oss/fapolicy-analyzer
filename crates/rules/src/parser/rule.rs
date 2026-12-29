/*
 * Copyright Concurrent Technologies Corporation 2021
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use nom::character::complete::space1;
use nom::sequence::terminated;

use crate::parser::parse::{end_of_rule, subject_object_parts, StrTrace, TraceResult};
use crate::parser::{decision, permission};
use crate::{Permission, Rule};

pub fn parse(i: StrTrace) -> TraceResult<Rule> {
    let (rest, dec) = terminated(decision::parse, space1)(i)?;
    // In colon-format rules a leading subject assignment takes the
    // daemon's default access permission. A bare "all" does not.
    let (rest, perm) = if !rest.current.starts_with("perm")
        && rest
            .current
            .split_ascii_whitespace()
            .next()
            .is_some_and(|v| v.contains('='))
    {
        (rest, Permission::Open)
    } else {
        terminated(permission::parse, space1)(rest)?
    };
    let (rest, so) = subject_object_parts(rest)?;
    let (rest, _) = end_of_rule(rest)?;
    Ok((
        rest,
        Rule {
            subj: so.subject,
            perm,
            obj: so.object,
            dec,
        },
    ))
}

pub fn parse_with_error_message(i: StrTrace) -> Result<Rule, String> {
    match parse(i) {
        Ok((_, r)) => Ok(r),
        Err(nom::Err::Error(e)) => Err(e.to_string()),
        _ => Err("Unrecognized error".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use crate::dir_type::DirType;
    use crate::{Decision, ObjPart, Object, Permission, Rvalue, SubjPart, Subject};

    use super::*;

    // todo;; need better error propagation, and then better negative tests
    #[test]
    fn bad_rules() {
        parse("deny_audit perm=open all : foo".into())
            .err()
            .unwrap();
        parse("deny_audit perm=open all trust=foo : all".into())
            .err()
            .unwrap();

        parse("deny_audit perm=open all : all trust=1 foo".into())
            .err()
            .unwrap();

        parse("deny_audit perm=open all : all trust=foo".into())
            .err()
            .unwrap();
    }

    #[test]
    fn parse_rule() {
        let (rem, r) = parse("deny_audit perm=any pattern=ld_so : all".into())
            .ok()
            .unwrap();
        assert_eq!(Decision::DenyAudit, r.dec);
        assert_eq!(Permission::Any, r.perm);
        assert_eq!(Subject::from(SubjPart::Pattern("ld_so".into())), r.subj);
        assert_eq!(Object::from(ObjPart::All), r.obj);
        assert!(rem.is_empty());

        let (rem, r) = parse("deny_audit perm=any all : all".into()).ok().unwrap();
        assert_eq!(Decision::DenyAudit, r.dec);
        assert_eq!(Permission::Any, r.perm);
        assert_eq!(Subject::from(SubjPart::All), r.subj);
        assert_eq!(Object::from(ObjPart::All), r.obj);
        assert!(rem.is_empty());

        let (rem, r) = parse("deny_audit perm=open all : device=/dev/cdrom".into())
            .ok()
            .unwrap();
        assert_eq!(Decision::DenyAudit, r.dec);
        assert_eq!(Permission::Open, r.perm);
        assert_eq!(Subject::from(SubjPart::All), r.subj);
        assert_eq!(Object::from(ObjPart::Device("/dev/cdrom".into())), r.obj);
        assert!(rem.is_empty());

        let (rem, r) = parse("deny_audit perm=open exe=/usr/bin/ssh : dir=/opt".into())
            .ok()
            .unwrap();
        assert_eq!(Decision::DenyAudit, r.dec);
        assert_eq!(Permission::Open, r.perm);
        assert_eq!(Subject::from(SubjPart::Exe("/usr/bin/ssh".into())), r.subj);
        assert_eq!(
            Object::from(ObjPart::Dir(DirType::Path("/opt".into()))),
            r.obj
        );
        assert!(rem.is_empty());

        let (rem, r) = parse("deny_audit perm=any all : ftype=application/x-bad-elf".into())
            .ok()
            .unwrap();
        assert_eq!(Decision::DenyAudit, r.dec);
        assert_eq!(Permission::Any, r.perm);
        assert_eq!(Subject::from(SubjPart::All), r.subj);
        assert_eq!(
            Object::from(ObjPart::FileType(Rvalue::Literal(
                "application/x-bad-elf".into()
            ))),
            r.obj
        );
        assert!(rem.is_empty());
    }
}
