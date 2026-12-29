/*
 * Copyright Concurrent Technologies Corporation 2026
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */

use crate::db::Entry;
use crate::dir_type::DirType;
use crate::parser::value::check_glob;
use crate::{ObjPart, Rule, Set, SetReference, SubjPart};
use std::collections::BTreeMap;

/// Release of the target daemon. Offline checks without release information
/// use the latest grammar the analyzer understands.
pub type Target = (u8, u8, u8);
pub const DEFAULT_TARGET: Target = (2, 0, 3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Integer,
    Signed,
    Unsigned,
    String,
}

fn infer(set: &Set, target: Target) -> Kind {
    // Older daemons inspect the first token and have just one numeric type.
    if target < (1, 3, 7) {
        return if set
            .values
            .first()
            .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        {
            Kind::Integer
        } else {
            Kind::String
        };
    }
    let mut kind = Kind::Unsigned;
    for value in &set.values {
        match value.parse::<i64>() {
            Ok(v) if v < 0 => kind = Kind::Signed,
            Ok(_) => {}
            Err(_) => return Kind::String,
        }
    }
    kind
}

/// Effective definitions are distinct from source operations. A use may
/// only refer to a name already encountered in compilation order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Registry {
    pub(crate) sets: BTreeMap<String, Set>,
}

impl Registry {
    fn define(&mut self, set: &Set, target: Target) -> Result<(), String> {
        let name = &set.name;
        if !set.append {
            if self.sets.contains_key(name) {
                return Err(format!("Set %{name} is already defined"));
            }
            self.sets.insert(name.clone(), set.clone());
            return Ok(());
        }
        if name != "languages" {
            return Err("Only %languages supports +=".into());
        }
        if target < (2, 0, 0) {
            return Err("%languages+= requires fapolicyd 2.0 or later".into());
        }
        let base = self
            .sets
            .get_mut(name)
            .ok_or("%languages must be defined before it can be extended")?;
        if infer(base, target) != Kind::String {
            return Err("%languages must be a string set".into());
        }
        for item in &set.values {
            check_glob("languages", item)?;
        }
        for item in &set.values {
            if !base.values.contains(item) {
                base.values.push(item.clone());
            }
        }
        Ok(())
    }

    fn reference(
        &self,
        reference: &SetReference,
        target: Target,
        warning: &mut Option<String>,
    ) -> Result<(), String> {
        let SetReference { field, name } = reference;
        let set = self
            .sets
            .get(name)
            .ok_or_else(|| format!("Set %{name} must be defined before use"))?;
        let expected = match field.as_str() {
            "uid" | "gid" | "auid" | "sessionid" | "pid" | "ppid" if target < (1, 3, 7) => {
                Kind::Integer
            }
            "uid" | "gid" | "auid" | "sessionid" => Kind::Unsigned,
            "pid" | "ppid" => Kind::Signed,
            _ => Kind::String,
        };
        let actual = infer(set, target);
        if actual != expected {
            return Err(format!(
                "Cannot assign %{name} ({actual:?}) to {field} ({expected:?} expected)"
            ));
        }
        for item in &set.values {
            match expected {
                Kind::Unsigned if item.parse::<u32>().is_err() => {
                    return Err(format!("Unsigned ID in %{name} out of range for {field}"))
                }
                Kind::Signed | Kind::Integer if item.parse::<i32>().is_err() => {
                    return Err(format!("Signed ID in %{name} out of range for {field}"))
                }
                _ => check_values(field, item, target, warning)?,
            }
        }
        Ok(())
    }

    fn rule(&self, rule: &Rule, target: Target) -> Result<Option<String>, String> {
        if target < (1, 4, 3) {
            if rule.subj.parts.len() > 8 {
                return Err("At most 8 subject fields are allowed before fapolicyd 1.4.3".into());
            }
            if rule.obj.parts.len() > 8 {
                return Err("At most 8 object fields are allowed before fapolicyd 1.4.3".into());
            }
        }
        let mut warning = None;
        for part in &rule.subj.parts {
            if target >= (1, 3, 6)
                && (matches!(part, SubjPart::Device(_))
                    || matches!(part, SubjPart::SetRef(r) if r.field == "device"))
            {
                return Err("Subject device was removed in fapolicyd 1.3.6".into());
            }
            match part {
                SubjPart::SetRef(r) => self.reference(r, target, &mut warning)?,
                SubjPart::Exe(values) => check_values("exe", values, target, &mut warning)?,
                SubjPart::Dir(dir) => check_dir(dir, target, &mut warning)?,
                SubjPart::Uid(id)
                | SubjPart::Gid(id)
                | SubjPart::Auid(id)
                | SubjPart::SessionId(id)
                    if target < (1, 3, 7) && *id > i32::MAX as u32 =>
                {
                    return Err("ID exceeds the signed range before fapolicyd 1.3.7".into());
                }
                SubjPart::Pid(id) | SubjPart::Ppid(id) if *id < 0 && target < (1, 3, 3) => {
                    return Err("Negative process IDs require fapolicyd 1.3.3 or later".into());
                }
                SubjPart::Identifiers { field, values } => {
                    for value in values {
                        if value.starts_with('-') {
                            if target < (1, 3, 3) {
                                return Err("Negative IDs require fapolicyd 1.3.3 or later".into());
                            }
                            if target >= (1, 3, 7) && !matches!(field.as_str(), "pid" | "ppid") {
                                return Err(format!("{field} requires an unsigned ID"));
                            }
                        }
                        if target < (1, 3, 7)
                            && value.parse::<u32>().is_ok_and(|id| id > i32::MAX as u32)
                        {
                            return Err(format!(
                                "{field} exceeds the signed range before fapolicyd 1.3.7"
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        for part in &rule.obj.parts {
            match part {
                ObjPart::SetRef(r) => self.reference(r, target, &mut warning)?,
                ObjPart::Path(values) => check_values("path", values, target, &mut warning)?,
                ObjPart::FileHash { legacy, values } => {
                    let field = if *legacy { "sha256hash" } else { "filehash" };
                    for item in values {
                        check_values(field, item, target, &mut warning)?;
                    }
                }
                ObjPart::Mode(values) => check_values("mode", values, target, &mut warning)?,
                ObjPart::Dir(dir) => check_dir(dir, target, &mut warning)?,
                _ => {}
            }
        }
        Ok(warning)
    }

    /// Return a replacement only for entries with a semantic diagnostic.
    pub(crate) fn validate(&mut self, entry: &Entry, text: &str, target: Target) -> Option<Entry> {
        use Entry::*;
        let quoted = target < (2, 0, 0) && (text.contains("=\"") || text.contains(",\""));
        let quote_error = "Quoted values require fapolicyd 2.0 or later";
        match entry {
            ValidSet(set) | SetWithWarning(set, _) => {
                let result = if quoted {
                    Err(quote_error.into())
                } else {
                    self.define(set, target)
                };
                result.err().map(|error| InvalidSet {
                    text: text.into(),
                    error,
                })
            }
            ValidRule(rule) | RuleWithWarning(rule, _) => {
                let result = if quoted {
                    Err(quote_error.into())
                } else {
                    self.rule(rule, target)
                };
                match result {
                    Ok(None) => None,
                    Ok(Some(w)) => Some(RuleWithWarning(rule.clone(), w)),
                    Err(error) => Some(Invalid {
                        text: text.into(),
                        error,
                    }),
                }
            }
            _ => None,
        }
    }
}

fn check_dir(dir: &DirType, target: Target, warning: &mut Option<String>) -> Result<(), String> {
    match dir {
        DirType::Untrusted => check_values("dir", "untrusted", target, warning),
        DirType::Path(values) => check_values("dir", values, target, warning),
        _ => Ok(()),
    }
}

fn check_values(
    field: &str,
    values: &str,
    target: Target,
    warning: &mut Option<String>,
) -> Result<(), String> {
    for item in values.split(',') {
        check_glob(field, item)?;
        if field == "mode" && target >= (1, 5, 0) {
            return Err("Object mode was removed in fapolicyd 1.5".into());
        }
        if matches!(field, "filehash" | "sha256hash") {
            let mixed = target >= (1, 4, 2);
            if !mixed && field == "filehash" {
                return Err("Use sha256hash before fapolicyd 1.4.2".into());
            }
            // The daemon compares strings. A noncanonical digest is an
            // advisory, not a parse error or evidence of a runtime match.
            let length_ok = item.len() == 64 || (mixed && matches!(item.len(), 32 | 40 | 128));
            if !length_ok
                || !item
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                *warning = Some(format!("Check {field} digest length and lowercase hexadecimal spelling without a prefix"));
            } else if mixed && field == "sha256hash" && warning.is_none() {
                *warning = Some(
                    "sha256hash is deprecated. Use filehash on fapolicyd 1.4.2 or later.".into(),
                );
            }
        }
        if target < (2, 0, 0) && item.starts_with("glob:") {
            return Err("Explicit glob: patterns require fapolicyd 2.0 or later".into());
        }
        if field == "path" && item == "ld_so" && target < (2, 0, 2) {
            *warning = Some("path=ld_so has no special meaning before fapolicyd 2.0.2".into());
        }
        if field == "dir" && item == "untrusted" && target >= (1, 6, 0) {
            *warning = Some(
                "dir=untrusted is deprecated. Review explicit object trust for execute rules."
                    .into(),
            );
        }
    }
    Ok(())
}
